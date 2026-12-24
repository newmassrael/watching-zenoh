#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a peer's bytes fuzzed into the package library on Windows: the
DLL as the package links it, instrumented, driven by a C program through the doors a program hands
its link's bytes to.

    pico_windows_fuzz.py --run PROFILE --seconds N --out DIR [--corpus DIR]      (on Windows)
    pico_windows_fuzz.py --adopt RECORD
    pico_windows_fuzz.py --selftest

`--run` builds the registered profile's library without std as the package build makes it
(`pico_windows_package.release_link_commands`, its package build) under rustc's AddressSanitizer
with libFuzzer's coverage, by the route `pico_upstream_programs.windows_host_library` builds it
under a sanitizer alone: the nightly of `crates/wz-fuzz/rust-toolchain.toml` with its standard
library rebuilt under the sanitizer, linked by the toolset's link.exe against MSVC's runtime of it,
the toolset's C runtime giving the DLL its entry (`crates/wz-msvc-runtime`), and the control of a
DLL's global read past its end passed first. It compiles `HARNESS` with MSVC's
`/fsanitize=address` against that DLL, the toolset's libFuzzer and zenoh-pico's headers carrying the
config.h of that build, seeds the corpus with the seeds the Rust target of the same input reads
(`fuzz_seeds.py pico_transport`), and fuzzes for N seconds. The run passes when the fuzzer ended 0,
ran inputs, and loaded the DLL's coverage, its counters and their addresses, which the harness hands
over by the bounds the DLL exports (`BOUNDS`) and has none of its own beside: a DLL whose counters
never reached the fuzzer was fuzzed blind. It writes `DIR/record.json`, the digest of the build it
fuzzed (`pico_windows_package.build_digest`) and the instrumentation beside it,
`DIR/fuzz.log`, and what the harness was built by and of beside them (`report_harness`); a crash is
written under `DIR/crashes/`.

`--adopt` writes a passing run's record into `deploy/release_proof_builds.json` under the run's lane
(`LANE`), refused when the digest it recorded is not the digest of its profile's resolved build in
this tree: what the lane fuzzed is then the package library's own but for the instrumentation, and
`release_proof_ledger_gate.py` takes the lane as of the package form while that holds.

The instrumented DLL is not packaged: no package is made of it, so it takes none of the package's
names or checks, and the package's toolchain pin is not asked of its nightly.
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import pico_upstream_programs as pup  # noqa: E402  the Windows host and its build under a sanitizer
from instrumentation import Instrumentation  # noqa: E402  what the library is built under
import pico_windows_package as pwp  # noqa: E402  the package's link, the digest, cl and the headers
import wz_config  # noqa: E402  the profile's resolved build

ROOT = Path(__file__).resolve().parent.parent.parent
HARNESS = ROOT / "crates" / "wz-fuzz" / "pico-dll" / "pico_transport.c"
TARGET = "pico_transport"
# The lane of docs/pico-windows-proof.md this run is; the selftest holds the ledger's row
# to it.
LANE = "L37"
LEDGER = ROOT / "docs" / "pico-windows-proof.md"
RECORDS = ROOT / "deploy" / "release_proof_builds.json"
RECORDS_SCHEMA = "wz-release-proof-builds/1"
RUN_SCHEMA = "wz-release-proof-fuzz-run/1"
FUZZ_SH = ROOT / "scripts" / "fuzz.sh"
# libFuzzer's coverage as scripts/fuzz.sh gives it to the targets it builds (`fuzz_rustflags`, which
# the selftest holds these to): its counters, its comparison tracing and no branch folding that
# would hide an edge. The sanitizer and the standard library are the sanitizer build's own
# (`Instrumentation.cargo_configs`); nothing of the library's code is changed (`cfg(fuzzing)` is
# not given), so what differs from the package build is the instrumentation alone.
COVERAGE = ("-Cpasses=sancov-module", "-Cllvm-args=-sanitizer-coverage-level=4",
            "-Cllvm-args=-sanitizer-coverage-inline-8bit-counters", "-Cllvm-args=-sanitizer-coverage-pc-table",
            "-Cllvm-args=-sanitizer-coverage-trace-compares", "-Cllvm-args=-simplifycfg-branch-fold-threshold=0")
# The bounds of the DLL's counters and of the table of their addresses, as the compiler's runtime
# marks them in an image (each `start` a 64-bit word before the first entry), exported from the DLL
# under names of the harness's own: the harness hands them to the fuzzer (`LLVMFuzzerInitialize`).
# The DLL's own constructor cannot. It calls the sanitizer's runtime, whose functions of these names do
# nothing until the program's start puts the fuzzer's in their place, and Windows runs a DLL's
# constructors before the program's start. The link fails where the instrumentation made none.
BOUNDS = {f"wz_fuzz_{what}_{end}": f"__{end}___sancov_{section}"
          for what, section in (("counters", "cntrs"), ("pcs", "pcs")) for end in ("start", "stop")}
BOUND_EXPORTS = tuple(f"-Clink-arg=/EXPORT:{name}={symbol},DATA" for name, symbol in BOUNDS.items())
# The link drops no section and folds none, where rustc's own arguments ask for both: a function's
# counters and the table of their addresses are sections of their own, and one of the two may be
# dropped or folded without the other, as where the counters are written from a function theirs was
# inlined in. The harness refuses an image whose counters and addresses are not as many.
KEEP_SECTIONS = ("-Clink-arg=/OPT:NOREF,NOICF",)
SANITIZER = "address"
INSTRUMENT = Instrumentation.under_sanitizer(SANITIZER, COVERAGE + BOUND_EXPORTS + KEEP_SECTIONS)
# libFuzzer, whose `main` drives the harness, named to the link by the width: the library
# `/fsanitize=fuzzer` puts among a `/MD` program's default libraries. The option itself is not given,
# as it also instruments the harness: cl writes counters of its edges and no table of their addresses,
# and libFuzzer ends at its start where the counters loaded and their addresses are not as many. The
# DLL is what is fuzzed, and its coverage has both.
FUZZER_LIB = {"x64": "clang_rt.fuzzer_MD-x86_64.lib", "x86": "clang_rt.fuzzer_MD-i386.lib"}
# The program's subsystem, from which the link takes its entry: it infers one from a `main` among the
# program's own objects, and this one's is in the library.
HARNESS_LINK = "/SUBSYSTEM:CONSOLE"
# A section of coverage, by its name and its bytes, in the two listings the run reads: `dumpbin
# /headers` of the harness's object, which names a section above its size, and the map of the link.
OBJECT_SECTION = re.compile(r"^\s*(\.\S+) name\s*$|^\s*([0-9A-Fa-f]+) size of raw data\s*$", re.M)
MAP_SECTION = re.compile(r"^\s*[0-9A-Fa-f]{4}:[0-9A-Fa-f]{8}\s+([0-9A-Fa-f]+)H\s+(\.\S+)", re.M)
COVERAGE_SECTION = ".SCOV"
# The longest input, scripts/fuzz.sh's `max_len` (a capture seed of 64 KiB and its arguments).
MAX_LEN = 64 * 1024 + 64
# The seconds one input may take before libFuzzer reports it as a hang.
INPUT_SECONDS = 60
# Past the fuzzing time, what replaying the corpus and ending may take; `-max_total_time` bounds
# the mutation loop alone.
SLACK_S = 1800
# The addresses of the counters loaded, which the DLL's coverage alone brings.
LOADED = re.compile(r"INFO: Loaded (\d+) PC tables?\s+\((\d+) PCs\)")
DONE = re.compile(r"Done (\d+) runs")


class Refusal(Exception):
    """The run will not be made as asked."""


def say(line: str) -> None:
    pwp.say(line)


def coverage_of_fuzz_sh(text: str) -> list[str]:
    """The flags of scripts/fuzz.sh's `fuzz_rustflags` array."""
    found = re.search(r"^fuzz_rustflags=\(\n(.*?)^\)", text, re.M | re.S)
    if found is None:
        raise Refusal(f"{FUZZ_SH.name} has no fuzz_rustflags array")
    return found.group(1).split()


def max_len_of_fuzz_sh(text: str) -> int | None:
    """scripts/fuzz.sh's `max_len`, where it is written as a sum of products of whole numbers."""
    found = re.search(r"^max_len=\$\(\(([0-9 *+]+)\)\)$", text, re.M)
    if found is None:
        return None
    return sum(eval_product(term) for term in found.group(1).split("+"))


def eval_product(term: str) -> int:
    out = 1
    for factor in term.split("*"):
        out *= int(factor.strip())
    return out


def harness_args(includes: list[pathlib.Path], link: list[str], exe: pathlib.Path, work: pathlib.Path,
                 arch: str) -> str:
    """The `cl` arguments that build `HARNESS` into `exe` against the import library `link` and
    libFuzzer's of the width `arch` (`FUZZER_LIB`): under the sanitizer with its debug information,
    the C runtime the DLL takes (`/MD`), the headers of `includes` and wz's own (`pwp.EXT_HEADER`),
    no incremental linking, and the map of the link beside `exe`."""
    words = [pwp.sanitized_cl(SANITIZER, work / f"{TARGET}-cl.pdb"), "/MD", "/utf-8", "/experimental:c11atomics"]
    words += [f'/I"{d}"' for d in [*includes, pwp.EXT_HEADER.parent]]
    words += [f'"{HARNESS}"'] + [f'"{x}"' for x in [*link, FUZZER_LIB[arch]]]
    words += [f'/Fe:"{exe}"', pwp.SANITIZED_LINK, HARNESS_LINK, f'/MAP:"{exe.with_suffix(".map")}"']
    return " ".join(words)


def object_coverage(listing: str) -> list[tuple[str, int]]:
    """The coverage sections of an object and the bytes of each, as `dumpbin /headers` lists them."""
    found, name = [], ""
    for section, size in OBJECT_SECTION.findall(listing):
        if section:
            name = section
        elif name.startswith(COVERAGE_SECTION):
            found.append((name, int(size, 16)))
    return found


def map_coverage(text: str) -> list[tuple[str, int]]:
    """The coverage sections the link laid in an image and the bytes of each, as its map lists them."""
    return [(name, int(size, 16)) for size, name in MAP_SECTION.findall(text) if name.startswith(COVERAGE_SECTION)]


def coverage_words(sections: list[tuple[str, int]]) -> str:
    return ", ".join(f"{name} {size} B" for name, size in sections) or "none"


def report_harness(host: pup.Windows, work: pathlib.Path, exe: pathlib.Path, args: str, said: str, arch: str,
                   out: pathlib.Path) -> None:
    """Leaves in `out` what the harness was built by and of, for a run whose fuzzer ends at its start:
    cl's arguments with what it and the link said (`harness-cl.txt`), the headers of its object and of
    its image (`harness-obj.txt`, `harness-exe.txt`) and the map of the link (`harness.map`); and
    says the coverage sections of the object and of the image, where the counters of an image come from."""
    (out / "harness-cl.txt").write_text(f"cl {pwp.C_STD} {args}\n\n{said}", encoding="utf-8")
    listed = {}
    for name, image in (("harness-obj.txt", work / f"{HARNESS.stem}.obj"), ("harness-exe.txt", exe)):
        listing = out / name
        asked = f'dumpbin /nologo /headers "{image}" > "{listing}"'
        if image.is_file() and host.run_in_vs(work, listing.stem, [asked]):
            listed[name] = listing.read_text(encoding="utf-8", errors="replace")
    link_map = exe.with_suffix(".map")
    laid = link_map.read_text(encoding="utf-8", errors="replace") if link_map.is_file() else ""
    (out / "harness.map").write_text(laid, encoding="utf-8")
    ours = object_coverage(listed["harness-obj.txt"]) if "harness-obj.txt" in listed else None
    say(f"pico-windows-fuzz {arch}: coverage sections of the harness's object: "
        + ("not read" if ours is None else coverage_words(ours))
        + "; of its image: " + (coverage_words(map_coverage(laid)) if laid else "not read"))


def fuzz_command(exe: pathlib.Path, corpus: pathlib.Path, crashes: pathlib.Path, seconds: int) -> list[str]:
    """The fuzzer's command: the corpus it grows, for `seconds`, crashes written under `crashes`."""
    return [str(exe), str(corpus), f"-max_total_time={seconds}", f"-max_len={MAX_LEN}",
            f"-timeout={INPUT_SECONDS}", f"-artifact_prefix={crashes}{os.sep}", "-print_final_stats=1"]


def run_findings(code: int, text: str) -> tuple[list[str], int]:
    """What the fuzzer's exit code and output show wrong, and the inputs it ran: a crash or any
    other end but 0, no input run, or no coverage of the DLL's."""
    findings = []
    if code != 0:
        report = pup.SANITIZER_REPORT.search(text)
        findings.append(f"the fuzzer ended {code}" + (f": {report.group(0).strip()}" if report else ""))
    if not any(int(m.group(1)) and int(m.group(2)) for m in LOADED.finditer(text)):
        findings.append("the fuzzer loaded no table of addresses, which the DLL's coverage brings: the library was "
                        "fuzzed blind")
    runs = max((int(m.group(1)) for m in DONE.finditer(text)), default=0)
    if runs == 0:
        findings.append("the fuzzer ran no input")
    return findings, runs


def run_record(profile: str, digest: str, arch: str, seconds: int, runs: int, findings: list[str],
               commit: str) -> dict:
    """What a run records of itself: the lane, the profile and the digest of what it fuzzed, the
    instrumentation beside that build, and its verdict."""
    return {"schema": RUN_SCHEMA, "lane": LANE, "target": TARGET, "profile": profile, "digest": digest,
            "build": "instrumented", "arch": arch,
            "instrumentation": INSTRUMENT.rustflags(pwp.ARCHES[arch][0]),
            "seconds": seconds, "runs": runs, "commit": commit, "verdict": "fail" if findings else "pass",
            "findings": findings}


def adopted(records: dict, run: dict, tree_digest) -> dict:
    """`records` (deploy/release_proof_builds.json) with the passing run `run`'s lane set to its
    profile and digest; refused for a run of another schema or lane, one that failed, and one whose
    digest is not `tree_digest(profile)`, the digest of that profile's build in this tree."""
    if records.get("schema") != RECORDS_SCHEMA or not isinstance(records.get("lanes"), dict):
        raise Refusal(f"{RECORDS.name} is not of schema {RECORDS_SCHEMA} with an object of lanes")
    if run.get("schema") != RUN_SCHEMA or run.get("lane") != LANE:
        raise Refusal(f"the record is not a run of {RUN_SCHEMA} of lane {LANE}")
    if run.get("verdict") != "pass":
        raise Refusal(f"the run did not pass: {'; '.join(run.get('findings') or ['no verdict'])}")
    profile = run.get("profile")
    want = tree_digest(profile)
    if run.get("digest") != want:
        raise Refusal(f"the run fuzzed the build of digest {run.get('digest')}, and {profile} resolves to {want} "
                      "in this tree: it fuzzed another build, so it is no record of this one")
    lanes = dict(records["lanes"])
    lanes[LANE] = {"profile": profile, "digest": want}
    return {**records, "lanes": dict(sorted(lanes.items()))}


def tree_digest(profile: str) -> str:
    return pwp.build_digest(pwp.resolve_profile(wz_config.load_decl(), profile))


def cmd_adopt(record: pathlib.Path) -> int:
    run = json.loads(record.read_text(encoding="utf-8"))
    records = json.loads(RECORDS.read_text(encoding="utf-8"))
    RECORDS.write_text(json.dumps(adopted(records, run, tree_digest), indent=2) + "\n", encoding="utf-8")
    say(f"pico-windows-fuzz: {RECORDS.relative_to(ROOT).as_posix()}: {LANE} is the run of {run['profile']} "
        f"at {run['commit']}, digest {run['digest']}")
    return 0


def commit_of() -> str:
    done = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                          encoding="utf-8")
    return done.stdout.strip() if done.returncode == 0 else "unknown"


def run_paths(out: pathlib.Path, corpus: pathlib.Path | None) -> tuple[pathlib.Path, pathlib.Path, pathlib.Path]:
    """The run's directory, its crashes' and its corpus', each absolute: the fuzzer runs in a directory
    of its own, where a path read against the caller's names another place."""
    out = out.resolve()
    return out, out / "crashes", (corpus.resolve() if corpus else out / "corpus")


def cmd_run(profile: str, seconds: int, out: pathlib.Path, corpus: pathlib.Path | None) -> int:
    if sys.platform != "win32":
        raise Refusal("the package library is fuzzed on a Windows host: its harness is compiled with MSVC's cl")
    if seconds <= 0:
        raise Refusal(f"--seconds is a positive number of seconds, not {seconds}")
    arch = pwp.arch_of_target(pup.host_triple())
    host = pup.Windows(pwp.ARCHES[arch][1], arch)
    out, crashes, corpus = run_paths(out, corpus)
    crashes.mkdir(parents=True, exist_ok=True)
    os.environ.update(INSTRUMENT.told(os.environ))
    digest = tree_digest(profile)
    with tempfile.TemporaryDirectory(prefix="pico-windows-fuzz-", ignore_cleanup_errors=True) as tmp:
        scratch = pathlib.Path(tmp)
        missing = host.compiler_missing(scratch, False)
        if missing:
            raise Refusal(missing)
        lib, _ = pup.windows_host_library(profile, scratch, INSTRUMENT, host)
        work = scratch / "harness"
        work.mkdir()
        exe = work / f"{TARGET}.exe"
        args = harness_args(lib.includes, lib.link, exe, work, arch)
        built, said = host.cl(work, TARGET, args)
        report_harness(host, work, exe, args, said, arch, out)
        if not built or not exe.is_file():
            raise Refusal(f"the harness did not build:\n{pup.tail(said, pup.COMPILE_TAIL_LINES)}")
        for dll in lib.runtime:
            shutil.copy2(dll, work / dll.name)
        import fuzz_seeds  # the seeds read the captures; only a run needs them
        seeded = fuzz_seeds.write(TARGET, corpus)
        say(f"pico-windows-fuzz {arch}: {lib.label}: {seeded} new seed(s) in {corpus}; fuzzing for {seconds} s")
        log = out / "fuzz.log"
        with log.open("w", encoding="utf-8", errors="replace") as sink:
            try:
                code = subprocess.run(fuzz_command(exe, corpus, crashes, seconds), cwd=work, stdout=sink,
                                      stderr=subprocess.STDOUT, timeout=seconds + SLACK_S).returncode
            except subprocess.TimeoutExpired:
                code = -1
        text = log.read_text(encoding="utf-8", errors="replace")
    findings, runs = run_findings(code, text)
    if code == -1:
        findings.append(f"the fuzzer was still running {seconds + SLACK_S} s after it started")
    record = run_record(profile, digest, arch, seconds, runs, findings, commit_of())
    (out / "record.json").write_text(json.dumps(record, indent=2) + "\n", encoding="utf-8")
    for finding in findings:
        say(f"pico-windows-fuzz {arch}: FAIL: {finding}")
    say(f"pico-windows-fuzz {arch}: {profile} (digest {digest}): {runs} input(s) run: "
        + ("FAIL" if findings else "PASS"))
    return 1 if findings else 0


def ledger_lane(text: str) -> dict[str, str] | None:
    """The cells of the ledger's row of `LANE`, by column, or None where it has none."""
    rows = [line for line in text.splitlines() if line.startswith("| lane |")]
    lane = [line for line in text.splitlines() if line.startswith(f"| {LANE} |")]
    if len(rows) != 1 or len(lane) != 1:
        return None
    names = [c.strip() for c in rows[0].strip().strip("|").split("|")]
    cells = [c.strip() for c in lane[0].strip().strip("|").split("|")]
    return dict(zip(names, cells)) if len(names) == len(cells) else None


def selftest() -> int:
    ok = bad = 0

    def expect(name: str, cond: bool, detail: object = "") -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  pico-windows-fuzz selftest FAIL: {name} {detail}", file=sys.stderr)

    fuzz_sh = FUZZ_SH.read_text(encoding="utf-8")
    flags = coverage_of_fuzz_sh(fuzz_sh)
    expect("the coverage is scripts/fuzz.sh's, and none of its flags that change the library's code",
           all(flag in flags for flag in COVERAGE) and "fuzzing" in flags
           and not any(flag in ("--cfg", "fuzzing") or flag.startswith(("-Zsanitizer", "-Cdebug-assertions"))
                       for flag in COVERAGE),
           (COVERAGE, flags))
    expect("the longest input is scripts/fuzz.sh's", max_len_of_fuzz_sh(fuzz_sh) == MAX_LEN,
           max_len_of_fuzz_sh(fuzz_sh))
    expect("the harness is in the tree", HARNESS.is_file(), HARNESS)
    declared = set(re.findall(r"^__declspec\(dllimport\) extern const uint64_t (\w+);$",
                              HARNESS.read_text(encoding="utf-8"), re.M))
    expect("the harness takes from the DLL the bounds the link exports, and no other",
           declared == set(BOUNDS) and sorted(BOUNDS.values()) == [
               "__start___sancov_cntrs", "__start___sancov_pcs", "__stop___sancov_cntrs", "__stop___sancov_pcs"]
           and "-Clink-arg=/EXPORT:wz_fuzz_counters_start=__start___sancov_cntrs,DATA" in BOUND_EXPORTS,
           (sorted(declared), BOUND_EXPORTS))
    expect("the instrumented link keeps every section, so each counter has its address",
           "-Clink-arg=/OPT:NOREF,NOICF" in INSTRUMENT.rustflags(pwp.ARCHES["x64"][0]),
           INSTRUMENT.rustflags(pwp.ARCHES["x64"][0]))
    work = pathlib.Path("w")
    args = harness_args([pathlib.Path("inc")], ["lib.lib"], work / "t.exe", work, "x64")
    expect("the harness compiles under the sanitizer and not under libFuzzer's instrumentation, against the DLL's "
           "import library, libFuzzer's of its C runtime and width and wz's headers, and links with no incremental "
           "linking",
           args.startswith(pwp.sanitized_cl("address", work / f"{TARGET}-cl.pdb") + " ")
           and args.count("/fsanitize") == 1 and '"clang_rt.fuzzer_MD-x86_64.lib"' in args
           and "clang_rt.fuzzer_MD-i386.lib" in harness_args([], [], work / "t.exe", work, "x86")
           and "," not in args.split()[0]
           and f'/I"{pwp.EXT_HEADER.parent}"' in args and '"lib.lib"' in args and "/MD" in args.split()
           and args.endswith(f'{pwp.SANITIZED_LINK} /SUBSYSTEM:CONSOLE /MAP:"{work / "t.map"}"'), args)
    headers = ("SECTION HEADER #4\n  .text$mn name\n       0 physical address\n     1A0 size of raw data\n"
               "SECTION HEADER #5\n.SCOV$CM name\n       0 physical address\n      D0 size of raw data\n")
    laid = (" Start         Length     Name                   Class\n"
            " 0001:00000000 0004f2d0H .text$mn                CODE\n"
            " 0003:00000000 00000008H .SCOV$CA                DATA\n"
            " 0003:00000008 000000d0H .SCOV$CM                DATA\n\n"
            "  Address         Publics by Value              Rva+Base               Lib:Object\n"
            " 0003:00000000       __start___sancov_cntrs     000000014012a000     thunk:sections.obj\n")
    expect("the coverage sections of an object and of an image are read with their bytes",
           object_coverage(headers) == [(".SCOV$CM", 208)]
           and map_coverage(laid) == [(".SCOV$CA", 8), (".SCOV$CM", 208)]
           and object_coverage(headers.split("SECTION HEADER #5")[0]) == [] and coverage_words([]) == "none"
           and coverage_words(map_coverage(laid)) == ".SCOV$CA 8 B, .SCOV$CM 208 B",
           (object_coverage(headers), map_coverage(laid)))
    command = fuzz_command(pathlib.Path("t.exe"), pathlib.Path("c"), pathlib.Path("x"), 30)
    expect("the fuzzer runs for the seconds given, from the corpus, with the input bound and crashes kept",
           command[:2] == ["t.exe", "c"] and "-max_total_time=30" in command and f"-max_len={MAX_LEN}" in command
           and any(c.startswith("-artifact_prefix=x") for c in command), command)

    paths = run_paths(pathlib.Path("o"), pathlib.Path("c"))
    expect("the run's directory, its crashes and its corpus are absolute, for a fuzzer run in another directory",
           paths == tuple(pathlib.Path.cwd().resolve() / p for p in ("o", "o/crashes", "c"))
           and run_paths(pathlib.Path("o"), None)[2] == paths[0] / "corpus", paths)

    loaded = ("INFO: Loaded 1 modules   (90311 inline 8-bit counters): 90311 [0x3, 0x4),\n"
              "INFO: Loaded 1 PC tables (90311 PCs): 90311 [0x5,0x6),\n")
    expect("a run that loaded the DLL's coverage, ran inputs and ended 0 passes",
           run_findings(0, loaded + "Done 5120 runs in 30 second(s)\n") == ([], 5120))
    found, _ = run_findings(0, loaded.splitlines()[0] + "\nDone 5120 runs in 30 second(s)\n")
    expect("a run with counters and no addresses, as cl instruments a program, fuzzed blind",
           len(found) == 1 and "blind" in found[0], found)
    found, _ = run_findings(1, loaded + "==7==ERROR: AddressSanitizer: heap-buffer-overflow on address\n")
    expect("a crash fails with the sanitizer's report, and a run that ran nothing fails",
           len(found) == 2 and "heap-buffer-overflow" in found[0] and "no input" in found[1], found)

    passing = run_record("p", "d1", "x64", 30, 5120, [], "c0ffee")
    records = {"about": "a", "schema": RECORDS_SCHEMA, "lanes": {"L01": {"profile": "q", "digest": "d0"}}}
    written = adopted(records, passing, lambda profile: "d1")
    expect("a passing run of this tree's build is written under its lane, the others and the text kept",
           written["lanes"] == {"L01": {"profile": "q", "digest": "d0"}, LANE: {"profile": "p", "digest": "d1"}}
           and written["about"] == "a" and records["lanes"] == {"L01": {"profile": "q", "digest": "d0"}}, written)

    def refused(fn) -> bool:
        try:
            fn()
        except Refusal:
            return True
        return False

    failing = run_record("p", "d1", "x64", 30, 0, ["the fuzzer ran no input"], "c0ffee")
    expect("a failed run, a run of another build, another lane or another schema is refused",
           refused(lambda: adopted(records, failing, lambda profile: "d1"))
           and refused(lambda: adopted(records, passing, lambda profile: "d2"))
           and refused(lambda: adopted(records, {**passing, "lane": "L01"}, lambda profile: "d1"))
           and refused(lambda: adopted({"schema": "x", "lanes": {}}, passing, lambda profile: "d1")))

    row = ledger_lane(LEDGER.read_text(encoding="utf-8"))
    expect(f"the ledger's {LANE} is this run: instrumented, Windows without std, the one library, a host "
           "profile, its harness and this script named",
           row is not None and row["build"] == "instrumented" and row["host"] == "windows" and row["form"] == "nostd"
           and row["library"] == "single" and row["profile"] in pwp.RELEASE_PROFILES
           and f"`{HARNESS.relative_to(ROOT).as_posix()}`" in row["programs"]
           and "`scripts/lib/pico_windows_fuzz.py`" in row["source"], row)
    print(f"  pico-windows-fuzz selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="a peer's bytes fuzzed into the package library on Windows",
                                     usage=__doc__.split("\n\n")[1])
    parser.add_argument("--run")
    parser.add_argument("--seconds", type=int)
    parser.add_argument("--out")
    parser.add_argument("--corpus")
    parser.add_argument("--adopt")
    parser.add_argument("--selftest", action="store_true")
    args = parser.parse_args(argv)
    try:
        if args.selftest:
            return selftest()
        if args.adopt:
            return cmd_adopt(pathlib.Path(args.adopt))
        if args.run and args.seconds is not None and args.out:
            return cmd_run(args.run, args.seconds, pathlib.Path(args.out),
                           pathlib.Path(args.corpus) if args.corpus else None)
        print(__doc__, file=sys.stderr)
        return 2
    except (Refusal, pup.Refusal, pwp.Refusal) as err:
        print(f"  pico-windows-fuzz REFUSED: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
