#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- a run of wz's C library read against the promise of its API:
trace validation of an api-trace run against docs/formal/WzApi.tla (Cirstea, Kuppe, Loillier and
Merz, SEFM 2024).

    api_trace_check.py TRACE [--java PATH] [--tla2tools JAR] [--workers N] [--timeout S] [--keep]
    api_trace_check.py --selftest

TRACE is one process's trace as the `api-trace` door of the pico C ABI records it and a test's
unit writes it (`docs/formal/api-trace/README.md`, "The trace"): a JSON Lines file, a header
then one event a line. The promise is of one session (`PicoApiService` speaks of "this
session"), so the trace is projected on each session the process opened, the events of the
others standing as the environment that one sees (their puts, their publishers and tokens), and
each projection is checked: the run is accepted when every projection is a behaviour of WzApi.
`docs/formal/api-trace/TraceWzApi.tla` takes each event as one step and lets the steps the
trace does not record come between them. TLC does the search, in a scratch directory under the
system's temporary directory, removed afterwards (--keep keeps it).

Exit status: 0 accepted, 1 refused (the first event of the first refused session no behaviour
takes is printed, with its seq), 2 no verdict: no java or tla2tools, a malformed trace, a trace
whose recorder lost events (a full ring: a trace with a gap judges nothing), a trace past what the
model covers, or TLC failing. The last line of the output is one JSON object:
{"trace": PATH, "accepted": BOOL, "events": N, "reason": TEXT}.

Tools: `formal_tools.py`, the one supply path of the TLA+ tools: --java, else JAVA, else
JAVA_HOME/bin/java, else the Java runtime a build machine's store keeps (`[tools.jre]` of bx.toml),
else java on PATH; --tla2tools, else TLA2TOOLS_JAR, else the store's TLC (`[tools.tlc]`), else the
TLC release SCE's judge pins (`vendor/sce/sce-build/src/formal/toolchain.json`), kept as
~/.cache/sce-formal/tla2tools-<version>.jar (`formal_tools.py --install`).

`--selftest` checks the keyexpr intersection and the projection on literals, then every trace of
`docs/formal/api-trace/traces.json`: each trace gives its declared verdict, a refused one at the
event it declares, and each altered trace (one field of one event of an accepted trace given
another value, one for every kind of event the trace holds) is refused at the very event that
was altered, so a trace that says too little to be checked is seen.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import formal_tools  # noqa: E402  (a sibling: the pinned TLA+ tools)
import jobs as wz_jobs  # noqa: E402  (a sibling: the one count of every pool's workers)

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
FORMAL = os.path.join(REPO, "docs", "formal")
TRACE_DIR = os.path.join(FORMAL, "api-trace")

# z_result_t codes a call's return answers, by the name the model gives them
# (crates/wz-capi-pico/src/result.rs: Z_OK, Z_ERR_SESSION_CLOSED, Z_ERR_ENTITY_UNKNOWN).
RC_NAMES = {0: "ok", -73: "closed", -110: "unknown"}
CALLS = ("open", "close", "declare", "undeclare", "get", "put", "reply")
EVENTS = set(CALLS) | {c + "_ret" for c in CALLS} | {
    "cb", "cb_ret", "drop", "final", "link", "settle"}
KINDS = ("sub", "qbl", "lsub", "pub", "token")
CLASSES = ("reliable_block", "reliable_drop", "best_effort")
ENV_QUERYABLE = "qx"
ENV_PUBLISHER = "penv"
ENV_KEY = "kenv"


class Refusal(Exception):
    """No verdict: exit status 2."""


def emit(path, accepted, events, reason):
    print(json.dumps({"trace": path, "accepted": accepted, "events": events, "reason": reason}))


# ---------------------------------------------------------------------------------------------
# Key expressions


def _chunk_tokens(chunk):
    """A chunk as its literal characters and its sub-chunk wildcards ($*), in order."""
    out, i = [], 0
    while i < len(chunk):
        if chunk.startswith("$*", i):
            out.append(None)
            i += 2
        else:
            out.append(chunk[i])
            i += 1
    return out


def _chunks_meet(a, b):
    """Whether some chunk matches both chunks: a verbatim chunk (`@...`) only itself, `*` every
    other chunk, `$*` any run of characters within the chunk."""
    if a.startswith("@") or b.startswith("@"):
        return a == b
    if a == "*" or b == "*":
        return True
    p, q = _chunk_tokens(a), _chunk_tokens(b)
    seen = {}

    def meet(i, j):
        key = (i, j)
        if key in seen:
            return seen[key]
        seen[key] = False
        if i == len(p) and j == len(q):
            res = True
        elif i < len(p) and p[i] is None:
            res = meet(i + 1, j) or (j < len(q) and meet(i, j + 1))
        elif j < len(q) and q[j] is None:
            res = meet(i, j + 1) or (i < len(p) and meet(i + 1, j))
        elif i < len(p) and j < len(q):
            res = p[i] == q[j] and meet(i + 1, j + 1)
        else:
            res = False
        seen[key] = res
        return res

    return meet(0, 0)


def intersects(a, b):
    """Whether two key expressions in canon form have a key in common, as zenoh intersects them:
    `*` one chunk, `**` any number of chunks, neither a verbatim chunk."""
    x, y = a.split("/"), b.split("/")
    seen = {}

    def meet(i, j):
        key = (i, j)
        if key in seen:
            return seen[key]
        seen[key] = False
        if i == len(x) and j == len(y):
            res = True
        elif i < len(x) and x[i] == "**":
            res = meet(i + 1, j) or (j < len(y) and not y[j].startswith("@") and meet(i, j + 1))
        elif j < len(y) and y[j] == "**":
            res = meet(i, j + 1) or (i < len(x) and not x[i].startswith("@") and meet(i + 1, j))
        elif i < len(x) and j < len(y):
            res = _chunks_meet(x[i], y[j]) and meet(i + 1, j + 1)
        else:
            res = False
        seen[key] = res
        return res

    return meet(0, 0)


# ---------------------------------------------------------------------------------------------
# The trace


def read_trace(path):
    try:
        with open(path, "r", encoding="utf-8") as f:
            lines = [line for line in f.read().splitlines() if line.strip()]
    except OSError as e:
        raise Refusal("cannot read the trace: %s" % e)
    if not lines:
        raise Refusal("the trace is empty")
    try:
        records = [json.loads(line) for line in lines]
    except ValueError as e:
        raise Refusal("a line of the trace is not JSON: %s" % e)
    return parse(records)


def parse(records):
    header = records[0]
    if not isinstance(header, dict) or header.get("kind") != "header" or header.get("v") != 1:
        raise Refusal("the first line is not a version 1 header")
    if header.get("lost") != 0:
        raise Refusal("the recorder lost %r events: a trace with a gap judges nothing"
                      % header.get("lost"))
    if header.get("world") not in ("closed", "open"):
        raise Refusal("the header's world is %r, not closed or open" % header.get("world"))
    keys = header.get("keys")
    if not isinstance(keys, list) or not all(isinstance(k, str) for k in keys):
        raise Refusal("the header has no list of keys")
    events = records[1:]
    for i, e in enumerate(events, 1):
        if not isinstance(e, dict) or e.get("seq") != i:
            raise Refusal("event %d has seq %r: seq counts from 1 with no gap"
                          % (i, e.get("seq") if isinstance(e, dict) else None))
        if e.get("ev") not in EVENTS:
            raise Refusal("event seq %d is %r, no event of the trace" % (i, e.get("ev")))
        if e["ev"] != "settle":
            for field in ("th", "ss"):
                if not isinstance(e.get(field), int) or isinstance(e.get(field), bool):
                    raise Refusal("event seq %d has no %s" % (i, field))
    return header, events


def key_of(keys, e):
    k = e.get("key")
    if not isinstance(k, int) or isinstance(k, bool) or not 0 <= k < len(keys):
        raise Refusal("event seq %d names key %r, not in the header" % (e["seq"], k))
    return k


def entities(header, events):
    """Every entity the trace declares or gets with: (session, number) -> its kind and key."""
    keys = header["keys"]
    table = {}
    for e in events:
        if e["ev"] in ("declare", "get"):
            kind = e.get("kind") if e["ev"] == "declare" else "get"
            if kind not in KINDS + ("get",):
                raise Refusal("event seq %d declares a %r" % (e["seq"], kind))
            ident = (e["ss"], e.get("e"))
            if ident in table:
                raise Refusal("event seq %d names entity %r of session %d again"
                              % (e["seq"], e.get("e"), e["ss"]))
            table[ident] = {"kind": kind, "key": key_of(keys, e)}
    return table


def entity_name(ss, e):
    return "e%d_%d" % (ss, e)


def token_name(key):
    return "tk%d" % key


def put_source(ss):
    return "put%d" % ss


def relevant_elsewhere(r, pubs, tokens):
    """Whether an event of another session is one TraceWzApi reads: its puts and gets, the
    declaration and the undeclaration of its publishers and tokens."""
    if r["ev"] in ("put", "put_ret", "get", "get_ret"):
        return True
    return r["ev"] in ("declare", "declare_ret", "undeclare") and (r["e"] in pubs
                                                                    or r["e"] in tokens)


def project(header, events, table, ss):
    """The records TraceWzApi reads for session ss, each with the seq of its event, and the
    model's constants for them."""
    keys = header["keys"]
    closed = header["world"] == "closed"
    by_key = {}
    for (s, n), ent in table.items():
        if ent["kind"] == "token":
            if ent["key"] in by_key:
                raise Refusal("two tokens are declared on %r: the model names a token by its key"
                              % keys[ent["key"]])
            by_key[ent["key"]] = (s, n)

    def model(s, n):
        ent = table.get((s, n))
        if ent is None:
            return None
        if ent["kind"] == "token":
            return token_name(ent["key"])
        return entity_name(s, n)

    subs, qbls, lsubs, gets, pubs, tokens = set(), set(), set(), set(), set(), set()
    sub_keys, put_keys, threads, handles = {}, set(), set(), set()
    pubs |= {put_source(e["ss"]) for e in events if "ss" in e}
    for (s, n), ent in table.items():
        name = model(s, n)
        if ent["kind"] == "pub":
            pubs.add(name)
        elif ent["kind"] == "token":
            tokens.add(name)
        elif ent["kind"] == "get":
            gets.add(name)
        elif s == ss:
            {"sub": subs, "qbl": qbls, "lsub": lsubs}[ent["kind"]].add(name)
            if ent["kind"] == "sub":
                sub_keys[name] = keys[ent["key"]]

    records, env_queries, puts, replies, env_samples = [], 0, 0, 0, 0
    owner = {}
    for (s, n), ent in table.items():
        if ent["kind"] in ("pub", "token"):
            owner.setdefault(s, []).append(model(s, n))
    depth, max_depth, link_lost = {}, 0, False
    for e in events:
        ev = e["ev"]
        own = ev == "settle" or e["ss"] == ss
        r = {"ev": ev, "op": "", "th": "", "e": "", "own": own, "rc": "", "p": "", "k": "",
             "c": "", "d": "", "h": "", "tk": "", "kind": "", "up": False}
        if ev != "settle":
            r["th"] = "t%d" % e["th"]
            threads.add(r["th"])
        if ev.endswith("_ret") and ev[:-4] in CALLS:
            r["op"] = ev[:-4]
            rc = e.get("rc")
            if rc is None and ev == "undeclare_ret":
                r["rc"] = ""
            elif not isinstance(rc, int) or isinstance(rc, bool):
                raise Refusal("event seq %d returns no rc" % e["seq"])
            else:
                r["rc"] = RC_NAMES.get(rc, "other")
        elif ev in CALLS:
            r["op"] = ev
        if ev in ("declare", "declare_ret", "undeclare", "undeclare_ret", "get", "get_ret",
                  "cb", "cb_ret", "drop"):
            name = model(e["ss"], e.get("e"))
            if name is None:
                raise Refusal("event seq %d names entity %r of session %d, never declared"
                              % (e["seq"], e.get("e"), e["ss"]))
            r["e"] = name
        if ev in ("get", "put", "reply", "cb"):
            r["d"] = str(e.get("d", ""))
        if ev in ("put", "put_ret"):
            n = e.get("e", 0)
            r["p"] = put_source(e["ss"]) if not n else model(e["ss"], n)
            if r["p"] is None:
                raise Refusal("event seq %d puts on publisher %r, never declared" % (e["seq"], n))
        if ev == "put":
            k = key_of(keys, e)
            put_keys.add(k)
            r["k"] = "k%d" % k
            if e.get("cls") not in CLASSES:
                raise Refusal("event seq %d puts in class %r" % (e["seq"], e.get("cls")))
            r["c"] = e["cls"]
            puts += 1
        if ev in ("reply", "reply_ret", "final") or (ev == "cb" and r["e"] in qbls):
            r["h"] = "h%d_%d" % (e["ss"], e.get("h", 0))
            if own:
                handles.add(r["h"])
        if ev == "cb" and r["e"] in qbls and own:
            env_queries += 1
        if ev == "cb" and r["e"] in subs and own:
            env_samples += 1
        if ev == "cb" and r["e"] in lsubs:
            r["tk"] = token_name(key_of(keys, e))
            tokens.add(r["tk"])
            if e.get("what") not in ("put", "del"):
                raise Refusal("event seq %d tells a liveliness %r" % (e["seq"], e.get("what")))
            r["kind"] = e["what"]
        if ev in ("reply", "cb"):
            replies += 1
        if ev == "link":
            r["up"] = bool(e.get("up"))
            link_lost = link_lost or not r["up"]
        if ev == "settle":
            # A settle states that every link held since the one before: a link lost meanwhile,
            # by any session, makes it state nothing.
            if link_lost:
                r["ev"] = "settle_void"
            link_lost = False
        if own and ev in ("undeclare", "close", "cb"):
            depth[r["th"]] = depth.get(r["th"], 0) + 1
        if own and ev in ("undeclare_ret", "close_ret", "cb_ret"):
            depth[r["th"]] = max(0, depth.get(r["th"], 0) - 1)
        max_depth = max([max_depth] + list(depth.values()))
        if not own and ev == "close_ret":
            # What another session's close ended: its publishers and tokens, as the data sees.
            for name in sorted(owner.get(e["ss"], [])):
                end = dict(r, ev="env_end", op="", rc="", e=name)
                records.append((e["seq"], end))
            continue
        if not own and not relevant_elsewhere(r, pubs, tokens):
            continue
        records.append((e["seq"], r))
    queries = set(gets)
    key_names = {"k%d" % k for k in put_keys}
    meets = {("k%d" % k, s) for k in put_keys for s, sk in sub_keys.items()
             if intersects(keys[k], sk)}
    if not closed:
        # Another process may get, and put on any key: a query and a sample for each callback
        # that may take one.
        queries |= {"rq%d" % i for i in range(1, env_queries + 1)}
        pubs.add(ENV_PUBLISHER)
        key_names.add(ENV_KEY)
        meets |= {(ENV_KEY, s) for s in subs}
        puts += env_samples
    consts = {
        "Closed": closed, "Pubs": sorted(pubs), "Keys": sorted(key_names), "Subs": sorted(subs),
        "Queries": sorted(queries), "Queryables": sorted(qbls | {ENV_QUERYABLE}),
        "Tokens": sorted(tokens), "LSubs": sorted(lsubs), "Threads": sorted(threads) or ["t0"],
        "Handles": sorted(handles), "Meets": sorted(meets), "MaxPuts": puts,
        "MaxReplies": replies + 1, "MaxDepth": max_depth + 1,
    }
    return records, consts


# ---------------------------------------------------------------------------------------------
# The module and the configuration of one projection


def tla(v):
    if isinstance(v, bool):
        return "TRUE" if v else "FALSE"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, str):
        return '"%s"' % v.replace("\\", "\\\\").replace('"', '\\"')
    if isinstance(v, tuple):
        return "<<" + ", ".join(tla(x) for x in v) + ">>"
    if isinstance(v, (list, set)):
        return "{" + ", ".join(tla(x) for x in v) + "}"
    raise Refusal("no TLA+ value for %r" % (v,))


FIELDS = ("ev", "op", "th", "e", "own", "rc", "p", "k", "c", "d", "h", "tk", "kind", "up")
SETS = ("Pubs", "Keys", "Subs", "Queries", "Queryables", "Tokens", "LSubs", "Threads", "Handles")


def write_run(dirpath, records, c):
    rows = ["[" + ", ".join("%s |-> %s" % (f, tla(r[f])) for f in FIELDS) + "]"
            for _seq, r in records]
    lines = ["---- MODULE TraceRun ----", "EXTENDS TraceWzApi", ""]
    # A definition of no argument is evaluated once and kept; the configuration's overrides name
    # them, so a literal is not built again at each use.
    lines.append("TraceLit == <<" + ",\n    ".join(rows) + ">>")
    for name in SETS:
        lines.append("%sLit == %s" % (name, tla(c[name])))
    lines.append("MeetsLit == %s" % tla([tuple(m) for m in c["Meets"]]))
    lines.append("====")
    with open(os.path.join(dirpath, "TraceRun.tla"), "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")
    cfg = ["INIT TraceInit", "NEXT TraceNext", "CHECK_DEADLOCK FALSE", "CONSTANTS",
           "    Trace <- TraceLit", "    Meets <- MeetsLit"]
    cfg += ["    %s <- %sLit" % (name, name) for name in SETS]
    cfg += ["    Intersects <- TraceIntersects",
            '    Wild = "wild"',
            '    EnvQbl = "%s"' % ENV_QUERYABLE,
            '    EnvPub = "%s"' % ENV_PUBLISHER,
            "    Closed = %s" % tla(c["Closed"]),
            "    MaxPuts = %d" % c["MaxPuts"],
            "    MaxReplies = %d" % c["MaxReplies"],
            "    MaxDepth = %d" % c["MaxDepth"],
            "    WaitsForCallbacks = TRUE", "    OneRoute = TRUE", "    StreamLink = TRUE",
            "    TimelyLink = TRUE", "    InsideWaits = FALSE", "    ProgramOrder = FALSE",
            "INVARIANT TraceAccepted", "CONSTRAINT TraceReach"]
    with open(os.path.join(dirpath, "TraceRun.cfg"), "w", encoding="utf-8") as f:
        f.write("\n".join(cfg) + "\n")


# ---------------------------------------------------------------------------------------------
# The tools


REACHED = re.compile(r'<<"TraceReached", (\d+)>>')
ACCEPTED_LINE = "Invariant TraceAccepted is violated"
FINISHED_LINE = "Model checking completed. No error has been found."


def tlc_error(out):
    lines = out.strip().splitlines()
    for i, line in enumerate(lines):
        if line.startswith("Error:") or "Semantic error" in line or "Parse Error" in line:
            return "\n".join(lines[i:i + 30])
    return "\n".join(lines[-15:])


def max_reached(out):
    return max((int(m.group(1)) for m in REACHED.finditer(out)), default=1)


def run_tlc(cmd, cwd, timeout):
    """TLC's output up to its verdict. Finding TraceAccepted violated settles the run as
    accepted, so TLC is stopped there; a run the timer stops before a verdict judges nothing."""
    try:
        proc = subprocess.Popen(cmd, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    except OSError as e:
        raise Refusal("cannot run java: %s" % e)
    expired = threading.Event()

    def expire():
        expired.set()
        proc.kill()

    timer = threading.Timer(timeout, expire)
    timer.start()
    lines, settled = [], False
    try:
        for raw in proc.stdout:
            line = raw.decode("utf-8", errors="replace")
            lines.append(line)
            if ACCEPTED_LINE in line:
                settled = True
                break
    finally:
        timer.cancel()
        if proc.poll() is None:
            proc.kill()
        proc.stdout.close()
        proc.wait()
    if not settled and expired.is_set():
        raise Refusal("TLC ran past %d s" % timeout)
    return "".join(lines)


def check_projection(records, consts, args, java, jar):
    """None when TLC accepts the projection, else the index (from 1) of the first record no
    behaviour takes."""
    scratch = tempfile.mkdtemp(prefix="wz-api-trace-")
    try:
        write_run(scratch, records, consts)
        library = os.pathsep.join([TRACE_DIR, FORMAL])
        cmd = [java, "-XX:+UseParallelGC", "-Djava.io.tmpdir=" + scratch,
               "-Dtlc2.tool.queue.IStateQueue=StateDeque", "-DTLA-Library=" + library,
               "-cp", jar, "tlc2.TLC", "-workers", str(args.workers),
               "-metadir", os.path.join(scratch, "meta"), "-config", "TraceRun.cfg",
               "TraceRun.tla"]
        out = run_tlc(cmd, scratch, args.timeout)
        if ACCEPTED_LINE in out:
            return None
        if FINISHED_LINE not in out:
            raise Refusal("TLC did not finish its search:\n" + tlc_error(out))
        return max_reached(out)
    finally:
        if args.keep:
            print("scratch kept: %s" % scratch)
        else:
            shutil.rmtree(scratch, ignore_errors=True)


def check_events(header, events, args):
    """(accepted, reason) for a parsed trace."""
    if not events:
        raise Refusal("the trace has no events")
    try:
        java = formal_tools.find_java(args.java)
        jar = formal_tools.find_tlc_jar(args.tla2tools)
    except formal_tools.Missing as e:
        raise Refusal(str(e))
    table = entities(header, events)
    sessions = sorted({e["ss"] for e in events if e["ev"] == "open"})
    if not sessions:
        raise Refusal("the trace opens no session")
    # Every session is checked, and the earliest event a session refuses is the run's: a later
    # session's refusal may be the consequence another session sees of it.
    first = None
    for ss in sessions:
        records, consts = project(header, events, table, ss)
        at = check_projection(records, consts, args, java, jar)
        if at is not None and (first is None or records[at - 1][0] < first[1]):
            first = (ss, records[at - 1][0])
    if first is None:
        return True, "every event of %d session(s) is a step of WzApi" % len(sessions)
    ss, seq = first
    e = events[seq - 1]
    return False, "session %d, seq %d: no behaviour of WzApi takes this event %s" % (
        ss, seq, json.dumps({k: v for k, v in e.items() if k != "seq"}, sort_keys=True))


def refused_seq(reason):
    m = re.search(r"seq (\d+):", reason)
    return int(m.group(1)) if m else None


# ---------------------------------------------------------------------------------------------
# The selftest


def selftest_literals():
    """The keyexpr intersection and the projection, on literals: a list of failures."""
    fails = []
    for a, b, want in (("a/b", "a/b", True), ("a/b", "a/c", False), ("a/*", "a/b", True),
                       ("a/*", "a/b/c", False), ("a/**", "a/b/c", True), ("a/**", "a", True),
                       ("**", "@x/a", False), ("@x/a", "@x/a", True), ("a/b$*", "a/bc", True),
                       ("a/$*c", "a/b$*", True), ("a/b$*", "a/c$*", False), ("*/b", "a/**", True),
                       ("a/**/c", "a/b/b/c", True), ("a/**/c", "a/b/d", False)):
        if intersects(a, b) != want or intersects(b, a) != want:
            fails.append("intersects(%r, %r) is not %r" % (a, b, want))
    header, events = parse([
        {"kind": "header", "v": 1, "lost": 0, "world": "closed", "keys": ["a/b", "a/*"]},
        {"seq": 1, "ev": "open", "th": 1, "ss": 1},
        {"seq": 2, "ev": "open_ret", "th": 1, "ss": 1, "rc": 0},
        {"seq": 3, "ev": "open", "th": 1, "ss": 2},
        {"seq": 4, "ev": "open_ret", "th": 1, "ss": 2, "rc": 0},
        {"seq": 5, "ev": "declare", "th": 1, "ss": 1, "e": 1, "kind": "sub", "key": 1},
        {"seq": 6, "ev": "declare_ret", "th": 1, "ss": 1, "e": 1, "rc": 0},
        {"seq": 7, "ev": "put", "th": 1, "ss": 2, "e": 0, "key": 0, "cls": "best_effort",
         "d": "x"},
        {"seq": 8, "ev": "put_ret", "th": 1, "ss": 2, "e": 0, "rc": 0},
    ])
    table = entities(header, events)
    records, consts = project(header, events, table, 1)
    if [seq for seq, _r in records] != [1, 2, 5, 6, 7, 8]:
        fails.append("session 1 sees %r, not its own events and the other's put"
                     % [seq for seq, _r in records])
    if consts["Meets"] != [("k0", "e1_1")] or consts["Pubs"] != ["put1", "put2"]:
        fails.append("session 1's constants are %r" % consts)
    records, consts = project(header, events, table, 2)
    if consts["Subs"] != [] or [seq for seq, _r in records] != [3, 4, 7, 8]:
        fails.append("session 2 sees %r with subscribers %r"
                     % ([seq for seq, _r in records], consts["Subs"]))
    for lost in (1, None):
        try:
            parse([{"kind": "header", "v": 1, "lost": lost, "world": "closed", "keys": []}])
            fails.append("a header with lost %r is read" % lost)
        except Refusal:
            pass
    return fails


def altered(events, alt):
    out = [dict(e) for e in events]
    seq = alt["seq"]
    if not 1 <= seq <= len(out) or out[seq - 1].get("ev") != alt["ev"]:
        raise Refusal("an alteration names seq %r, which is no %r event" % (seq, alt["ev"]))
    if alt["field"] not in out[seq - 1]:
        raise Refusal("an alteration of seq %d names %r, a field the event has not"
                      % (seq, alt["field"]))
    out[seq - 1][alt["field"]] = alt["value"]
    return out


def selftest(args):
    fails = selftest_literals()
    for f in fails:
        print("FAIL %s" % f, flush=True)
    manifest_path = os.path.join(TRACE_DIR, "traces.json")
    try:
        with open(manifest_path, "r", encoding="utf-8") as f:
            manifest = json.load(f)
    except (OSError, ValueError) as e:
        raise Refusal("cannot read %s: %s" % (manifest_path, e))
    declared = {t["trace"] for t in manifest["traces"]}
    present = {n for n in os.listdir(os.path.join(TRACE_DIR, "traces")) if n.endswith(".jsonl")}
    for name in sorted(present ^ declared):
        fails.append("%s is %s" % (name, "not declared in traces.json" if name in present
                                   else "declared and missing"))
        print("FAIL %s" % fails[-1], flush=True)
    # The traces are judged by TLC: without it the selftest has no verdict on them (exit 2), which
    # a lane reads as a missing tool, not as a refused trace.
    try:
        formal_tools.find_java(args.java)
        formal_tools.find_tlc_jar(args.tla2tools)
    except formal_tools.Missing as e:
        if fails:
            print("%d failure(s) before the traces, which TLC judges: %s" % (len(fails), e))
            return False
        raise Refusal("the traces are judged by TLC: %s" % e)
    # Every kind of event an accepted trace holds is altered in some accepted trace, or the
    # manifest says why no change of it is refused at its step.
    kinds, covered = set(), set(manifest.get("unaltered", {}))
    cases = passed = 0
    again = []
    for t in manifest["traces"]:
        header, events = read_trace(os.path.join(TRACE_DIR, "traces", t["trace"]))
        runs = [(t["trace"], events, t["expect"], t.get("refused_at"))]
        if t["expect"] == "accepted":
            kinds |= {e["ev"] for e in events}
            covered |= {a["ev"] for a in t.get("altered", [])}
            for a in t.get("altered", []):
                # A change refused only later says the event carried less than its step needs:
                # allowed where the declaration says why (a begin read at its return).
                if a.get("refused_at", a["seq"]) != a["seq"] and not a.get("why"):
                    fails.append("%s alters seq %d, refused at %d with no why"
                                 % (t["trace"], a["seq"], a["refused_at"]))
                    print("FAIL %s" % fails[-1], flush=True)
                runs.append(("%s altered at seq %d (%s %s=%r)" % (
                    t["trace"], a["seq"], a["ev"], a["field"], a["value"]),
                    altered(events, a), "refused", a.get("refused_at", a["seq"])))
        for name, evs, want, at in runs:
            cases += 1
            try:
                accepted, reason = check_events(header, evs, args)
            except Refusal as e:
                fails.append("%s: no verdict: %s" % (name, e))
                print("FAIL %s" % fails[-1], flush=True)
                continue
            got = "accepted" if accepted else "refused"
            if len(again) < 2 and runs[0][2] == "accepted" and len(runs) > 1:
                again.append((name, header, evs, (accepted, refused_seq(reason))))
            ok = got == want and (accepted or at is None or refused_seq(reason) == at)
            passed += ok
            print("%s %s: %s %s" % ("pass" if ok else "FAIL", name, got, reason), flush=True)
            if not ok:
                fails.append(name)
    # Red if a verdict depends on TLC's workers: an accepted trace and its first alteration are
    # judged again with another count of them.
    other = argparse.Namespace(**{**vars(args), "workers": 1 if args.workers > 1 else 2})
    for name, header, evs, verdict in again:
        try:
            accepted, reason = check_events(header, evs, other)
        except Refusal as e:
            accepted, reason = None, str(e)
        same = (accepted, refused_seq(reason)) == verdict
        if not same:
            fails.append("%s: judged otherwise with %d worker(s) than with %d: %s"
                         % (name, other.workers, args.workers, reason))
        print("%s %s with %d worker(s)" % ("pass" if same else "FAIL", name, other.workers),
              flush=True)
    if len(again) < 2:
        fails.append("no accepted trace with an alteration to judge with another count of workers")
    for ev in sorted(kinds - covered):
        fails.append("the accepted traces hold %s events and no alteration of one" % ev)
        print("FAIL %s" % fails[-1], flush=True)
    print("%d of %d traces gave their verdict; %d failure(s)" % (passed, cases, len(fails)))
    return not fails


def main():
    parser = argparse.ArgumentParser(description="Check an api-trace run against WzApi.")
    parser.add_argument("trace", nargs="?")
    parser.add_argument("--selftest", action="store_true")
    parser.add_argument("--java")
    parser.add_argument("--tla2tools")
    parser.add_argument("--workers", type=int, default=wz_jobs.jobs(),
                        help="TLC's workers (default: scripts/lib/jobs.py)")
    parser.add_argument("--timeout", type=int, default=3600, help="seconds")
    parser.add_argument("--keep", action="store_true", help="keep the scratch directory")
    args = parser.parse_args()
    if args.selftest:
        try:
            return 0 if selftest(args) else 1
        except Refusal as e:
            print("selftest could not run: %s" % e)
            return 2
    if not args.trace:
        parser.print_usage()
        emit(None, False, 0, "no trace given")
        return 2
    try:
        header, events = read_trace(args.trace)
        accepted, reason = check_events(header, events, args)
    except Refusal as e:
        print("cannot check %s: %s" % (args.trace, e))
        emit(args.trace, False, 0, str(e))
        return 2
    print("%s: %s" % ("accepted" if accepted else "refused", reason))
    emit(args.trace, accepted, len(events), reason)
    return 0 if accepted else 1


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main())
