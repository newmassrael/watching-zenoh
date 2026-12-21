#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""The checks of the application-plane oracle lane (scripts/app-plane-oracle.sh).

The lane exchanges protected frames and replay answers between wz's party and a deployment's
party, both ways, and this file is the part of it that holds no process: it reads the lane
file a deployment hands over, writes one check directory per check for the two parties, and
judges the transcripts the parties printed. The contract the two parties share is
docs/design/app-plane-oracle.md's; nothing here knows any deployment's layout, constants or values.

    oracle.py prepare <lane-file> <scratch>   the check directories and the lane's own lists
    oracle.py judge <scratch>                 one line per check aspect, then the verdict
    oracle.py party-words <scratch> [<word>...]
                                              the configure words the lane adds to the
                                              deployment's party, after the caller's words
    oracle.py party-readback <scratch> <build> <configure log>
                                              the party's configure read back against them
    oracle.py --selftest                      the plans, the refusals and the judge, on
                                              synthetic transcripts

Exit status: 0 PASS (or prepared), 1 FAIL, 2 a lane file or the party's configure refused.
"""

from __future__ import annotations

import functools
import ipaddress
import json
import re
import shutil
import sys
import tempfile
from pathlib import Path

KINDS = ("e2e", "replay")
NAME = re.compile(r"^[a-z0-9][a-z0-9-]*$")
BUILD_ENV = re.compile(r"^WZ_(POLICY|LIMIT)_[A-Z0-9_]+$")
MAX_FRAMES = 256
DIRECTIONS = ("wz-sends", "peer-sends")
# The policy a replay check's shape is: the lane states it per build, never the lane file.
SHAPE_POLICY = "WZ_POLICY_REPLAY_REPLY_SHAPE"
# The policy that says how wz's build derives a zid the configuration states none of.
ZID_POLICY = "WZ_POLICY_ZID_DERIVATION"
# The policy that names the session's key-wire form in wz's build.
KEY_WIRE_POLICY = "WZ_POLICY_KEY_WIRE_FORM"
# The variable of wz's build that names the file of the session profiles the build declares
# (crates/wz-session-core/src/profile_table.rs): the lane hands it the file wz.session_profiles names.
SESSION_PROFILES_ENV = "WZ_SESSION_PROFILES_FILE"
# The deployment's party's cache variables the lane binds to the lane file: the key-wire form
# the party is built with, and the file holding the dictionary it compiles in.
PARTY_KEY_WIRE = "WZ_ORACLE_KEY_WIRE"
PARTY_KEY_IDS = "WZ_ORACLE_KEY_IDS"
# A configure word that would hide from the lane a bound variable the party never reads.
NO_UNUSED_WARNING = "--no-warn-unused-cli"
LIB = Path(__file__).resolve().parents[2] / "scripts" / "lib"


class Refused(Exception):
    """A lane file the lane cannot run, said by name."""


# ── the plan ────────────────────────────────────────────────────────────────


def payload(index: int, length: int) -> bytes:
    """Frame `index`'s payload: synthetic bytes, different for every frame."""
    return bytes((0xA5 ^ (index * 31 + j * 7)) & 0xFF for j in range(length))


def e2e_plan(length: int, beyond: int) -> list[tuple[str, bytes]]:
    """The frames a sender builds, in order, and what it does with each.

    send: put once. twice: put twice (the second is a repeated counter). hold: build it,
    which spends its counter, and put nothing (a gap). corrupt: put a copy with its last
    byte XOR 0x01, then the frame. `beyond` frames are held in one run, which the lane file
    states is past the deployment's allowance for a gap.
    """
    actions = ["send", "send", "twice", "hold", "send"]
    actions += ["hold"] * beyond
    actions += ["send", "send", "send", "corrupt", "send"]
    return [(action, payload(i, length)) for i, action in enumerate(actions)]


def arrivals(plan: list[tuple[str, bytes]]) -> list[tuple[int, str]]:
    """What a receiver is handed, in order: (plan index, what it is)."""
    out: list[tuple[int, str]] = []
    for i, (action, _) in enumerate(plan):
        if action == "send":
            out.append((i, "frame"))
        elif action == "twice":
            out += [(i, "frame"), (i, "repeat")]
        elif action == "corrupt":
            out += [(i, "corrupt"), (i, "frame")]
    return out


def e2e_anchors(plan: list[tuple[str, bytes]]) -> dict[int, str]:
    """Arrival -> the class every implementation owes it; the others are compared only.

    The first two frames are intact (the first is a stream's baseline), the repeat breaks
    the counter rule, the first frame after the held run does too (the lane file says the
    run is past the allowance), and the corrupted copy fails its integrity.
    """
    got = arrivals(plan)
    anchors = {0: "intact", 1: "intact", 2: "intact"}
    for n, (_, what) in enumerate(got):
        if what == "repeat":
            anchors[n] = "counter"
        if what == "corrupt":
            anchors[n] = "integrity"
    first_hold = next(i for i, (a, _) in enumerate(plan) if a == "hold")
    run_end = max(i for i, (a, _) in enumerate(plan) if a == "hold")
    if run_end > first_hold:
        after_run = next(n for n, (i, _) in enumerate(got) if i > run_end)
        anchors[after_run] = "counter"
    return anchors


# ── prepare ─────────────────────────────────────────────────────────────────


def _text(check: dict, field: str, base: Path, required: bool = True) -> str | None:
    """A profile or values document: inline JSON, or a path relative to the lane file."""
    value = check.get(field)
    if value is None:
        if required:
            raise Refused(f"check {check.get('name')!r}: no {field}")
        return None
    if isinstance(value, str):
        path = base / value
        if not path.is_file():
            raise Refused(f"check {check.get('name')!r}: {field} names {value}, which is not a file")
        return path.read_text(encoding="utf-8")
    if isinstance(value, dict):
        return json.dumps(value)
    raise Refused(f"check {check.get('name')!r}: {field} is neither a document nor a path")


def _positive(check: dict, field: str, default: int | None = None) -> int:
    value = check.get(field, default)
    if not isinstance(value, int) or isinstance(value, bool) or value < 1:
        raise Refused(f"check {check.get('name')!r}: {field} must be a positive integer, not {value!r}")
    return value


def _count(check: dict, field: str, default: int) -> int:
    value = check.get(field, default)
    if not isinstance(value, int) or isinstance(value, bool) or value < 0:
        raise Refused(f"check {check.get('name')!r}: {field} must be an integer >= 0, not {value!r}")
    return value


def read_lane(text: str, base: Path) -> dict:
    """The lane file, checked for the lane's own shape; the documents it carries are the
    parties' to read. `base` is the lane file's directory, which a path the file states is read
    from."""
    try:
        lane = json.loads(text)
    except json.JSONDecodeError as err:
        raise Refused(f"the lane file is not JSON: {err}") from err
    if not isinstance(lane, dict):
        raise Refused("the lane file is not a JSON object")
    checks = lane.get("checks")
    if not isinstance(checks, list) or not checks:
        raise Refused("the lane file names no check")
    seen: set[str] = set()
    for check in checks:
        if not isinstance(check, dict):
            raise Refused("a check is not a JSON object")
        name = check.get("name")
        if not isinstance(name, str) or not NAME.match(name):
            raise Refused(f"check name {name!r} is not lower-case letters, digits and dashes")
        if name in seen:
            raise Refused(f"check {name!r} is named twice")
        seen.add(name)
        if check.get("kind") not in KINDS:
            raise Refused(f"check {name!r}: kind {check.get('kind')!r} is not one of {', '.join(KINDS)}")
        if not isinstance(check.get("key"), str) or not check["key"]:
            raise Refused(f"check {name!r}: no key")
    wz = lane.get("wz", {})
    if not isinstance(wz, dict):
        raise Refused("wz is not a JSON object")
    features = wz.get("features", "")
    if not isinstance(features, str) or not re.match(r"^[a-z0-9,-]*$", features):
        raise Refused(f"wz.features {features!r} is not a comma list of feature names")
    env = wz.get("build_env", {})
    if not isinstance(env, dict):
        raise Refused("wz.build_env is not a JSON object")
    for key, value in env.items():
        if not BUILD_ENV.match(key):
            raise Refused(f"wz.build_env names {key}: only WZ_POLICY_* and WZ_LIMIT_* are a build's to state")
        if key == SHAPE_POLICY:
            raise Refused(f"wz.build_env names {key}: the lane builds it from each check's segment")
        if not isinstance(value, str) or not re.match(r"^[A-Za-z0-9_.-]+$", value):
            raise Refused(f"wz.build_env {key} = {value!r} is not a plain value")
    session = lane.get("session", {})
    if not isinstance(session, dict):
        raise Refused("session is not a JSON object")
    mode = session.get("connect_mode", "client")
    if mode not in ("client", "peer"):
        raise Refused(f"session.connect_mode {mode!r} is neither client nor peer")
    if "owned_address" in session:
        read_owned_address(session["owned_address"], features)
    if "profile" in session:
        read_profile(session["profile"], features, lane_profiles(lane, base))
    # wz's party dials in one direction of every check, and a node that only dials has no
    # listener to derive its zid from: under address-ports it opens only with its own address.
    if env.get(ZID_POLICY) == "address-ports" and "owned_address" not in session:
        raise Refused(f"wz.build_env {ZID_POLICY} = address-ports derives each zid from the "
                      "node's own address, and wz's party dials in one direction of every check "
                      "with no listener to take one from: state session.owned_address")
    if "key_ids" in lane:
        read_key_ids(lane["key_ids"], features)
    return lane


def key_problem(key: str) -> str | None:
    """Why `key` is not a canonical key expression; None when it is.

    The rules of zenoh's canon: no empty chunk (so no leading, trailing or doubled slash),
    no `#` or `?`, `$` only as `$*` inside a longer chunk, `*` alone or as `**` alone, never
    `**/**` and never `**/*` (whose canon is `*/**`). The session's own door judges the same
    rules again at open; this answers before anything is built.
    """
    if not key:
        return "it is empty"
    chunks = key.split("/")
    for n, chunk in enumerate(chunks):
        if not chunk:
            return "it has an empty chunk"
        if any(c in chunk for c in "#? \t\r\n"):
            return f"chunk {chunk!r} holds a character no key expression holds"
        if chunk in ("*", "**"):
            if chunk == "**" and n + 1 < len(chunks) and chunks[n + 1] in ("*", "**"):
                return f"'**/{chunks[n + 1]}' is not canonical"
            continue
        if chunk == "$*":
            return "chunk '$*' is not canonical: it is '*'"
        bare = chunk.replace("$*", "")
        if "*" in bare or "$" in bare:
            return f"chunk {chunk!r} holds '*' or '$' outside a '$*'"
        if "$*$*" in chunk:
            return f"chunk {chunk!r} repeats '$*'"
    return None


def read_owned_address(text: object, features: str) -> str:
    """The node's own IPv4 address wz's party states in every role, checked; refused by name.

    The session's own door judges it again at open; this answers before anything is built.
    """
    if "config-document" not in features.split(","):
        raise Refused("session.owned_address is given but wz.features does not name "
                      "config-document, so wz's build would have no door to state it through")
    if not isinstance(text, str):
        raise Refused("session.owned_address is not a string")
    try:
        address = ipaddress.IPv4Address(text)
    except ValueError as err:
        raise Refused(f"session.owned_address {text!r} is not an IPv4 address: {err}") from err
    if str(address) != text:
        raise Refused(f"session.owned_address {text!r} is not written as {address}")
    if address.is_unspecified or address.is_multicast or text == "255.255.255.255":
        raise Refused(f"session.owned_address {text!r} names no node")
    return text


def read_profile(name: object, features: str, profiles: dict[str, dict[str, str]]) -> dict[str, str]:
    """The values of the profile wz's party names in every role (`zext/profile`), checked; refused
    by name.

    wz's party states it in the document it hands its config, so the build needs the document
    door; the name is one of `profiles`, those wz's build holds (`lane_profiles`). The session's
    own door judges it again at open, against what the build's domains allow.
    """
    if "config-document" not in features.split(","):
        raise Refused("session.profile is given but wz.features does not name config-document, "
                      "so wz's build would have no door to state it through")
    if not isinstance(name, str):
        raise Refused("session.profile is not a string")
    if name not in profiles:
        raise Refused(f"session.profile {name!r} is not a profile the build declares "
                      f"({', '.join(sorted(profiles))})")
    return profiles[name]


def read_key_ids(key_ids: object, features: str) -> tuple[list[tuple[int, str]], dict[str, str]]:
    """The shared key-id dictionary and the per-endpoint forms, checked; refused by name."""
    if "shared-key-ids" not in features.split(","):
        raise Refused("key_ids is given but wz.features does not name shared-key-ids, "
                      "so wz's build would have no dictionary to hand it")
    if not isinstance(key_ids, dict):
        raise Refused("key_ids is not a JSON object")
    entries = key_ids.get("dictionary")
    if not isinstance(entries, list) or not entries:
        raise Refused("key_ids.dictionary is not a non-empty list")
    out: list[tuple[int, str]] = []
    ids: set[int] = set()
    keys: set[str] = set()
    for entry in entries:
        if not isinstance(entry, dict):
            raise Refused("a key_ids.dictionary entry is not a JSON object")
        ident, key = entry.get("id"), entry.get("key")
        if not isinstance(ident, int) or isinstance(ident, bool) or not 1 <= ident <= 0xFFFF:
            raise Refused(f"key_ids: id {ident!r} is not 1 to 65535 (0 names no key)")
        if not isinstance(key, str):
            raise Refused(f"key_ids: id {ident} has no key")
        problem = key_problem(key)
        if problem is not None:
            raise Refused(f"key_ids: key {key!r} is not a canonical key expression: {problem}")
        if ident in ids:
            raise Refused(f"key_ids: id {ident} is named twice")
        if key in keys:
            raise Refused(f"key_ids: key {key!r} is named twice")
        ids.add(ident)
        keys.add(key)
        out.append((ident, key))
    forms = key_ids.get("forms", {})
    if not isinstance(forms, dict):
        raise Refused("key_ids.forms is not a JSON object")
    for side, form in forms.items():
        if side not in ("listen", "connect"):
            raise Refused(f"key_ids.forms names {side!r}: a form is stated for listen or connect")
        forms_declared = key_wire_declared()[0]
        if form not in forms_declared:
            raise Refused(f"key_ids.forms.{side} {form!r} is not one of {', '.join(forms_declared)}")
    return out, dict(forms)


def _segment(check: dict, base: Path, out: Path, params: dict) -> None:
    """A check's optional segment profile: written beside the check, and its params set."""
    segment = check.get("segment")
    params["segmented"] = 0
    if segment is None:
        return
    name = check["name"]
    if not isinstance(segment, dict):
        raise Refused(f"check {name!r}: segment is not a JSON object")
    segment = dict(segment, name=name)
    (out / "segment-profile.json").write_text(_text(segment, "profile", base) or "", encoding="utf-8")
    (out / "segment-values.json").write_text(_text(segment, "values", base) or "", encoding="utf-8")
    params["segmented"] = 1
    params["first_transfer"] = _count(segment, "first_transfer", 0)
    params["chunk_bytes"] = _positive(segment, "chunk_bytes")


def prepare(lane_path: Path, scratch: Path) -> list[str]:
    """Write the check directories and the lane's lists; the lines of checks.tsv."""
    base = lane_path.parent
    lane = read_lane(lane_path.read_text(encoding="utf-8"), base)
    rows: list[str] = []
    checks_dir = scratch / "checks"
    if checks_dir.exists():
        shutil.rmtree(checks_dir)
    dictionary: list[tuple[int, str]] = []
    forms: dict[str, str] = {}
    if "key_ids" in lane:
        dictionary, forms = read_key_ids(lane["key_ids"], lane.get("wz", {}).get("features", ""))
    party_form = party_key_wire(lane, dictionary, forms, lane_profiles(lane, base))
    owned = lane.get("session", {}).get("owned_address")
    profile = lane.get("session", {}).get("profile")
    for check in lane["checks"]:
        name = check["name"]
        out = checks_dir / name
        out.mkdir(parents=True)
        length = _positive(check, "payload_len")
        params = {"kind": check["kind"], "key": check["key"],
                  "first_counter": _count(check, "first_counter", 0),
                  "frame_max": length + 256}
        for side, form in sorted(forms.items()):
            params[f"key_form_{side}"] = form
        if owned is not None:
            params["owned_address"] = owned
        if profile is not None:
            params["profile"] = profile
        if dictionary:
            (out / "key-ids").write_text("".join(f"{i} {k}\n" for i, k in dictionary), encoding="utf-8")
        (out / "profile.json").write_text(_text(check, "profile", base) or "", encoding="utf-8")
        (out / "values.json").write_text(_text(check, "values", base) or "", encoding="utf-8")
        variant = "frame"
        if check["kind"] == "e2e":
            beyond = _positive(check, "skip_beyond_gap")
            plan = e2e_plan(length, beyond)
            if len(plan) > MAX_FRAMES:
                raise Refused(f"check {name!r}: skip_beyond_gap {beyond} makes more than {MAX_FRAMES} frames")
            params["expect"] = len(arrivals(plan))
            # Live frames cut into pieces: the receiving side joins them before it judges, which
            # wz does in the replay subscriber under the segmented reply shape, on a suffix no
            # cache serves.
            _segment(check, base, out, params)
            if params["segmented"]:
                params["suffix"] = check.get("suffix") or "/lane-no-cache"
                params["depth"] = 1
                variant = "segmented"
                held = lane.get("wz", {}).get("build_env", {}).get("WZ_POLICY_REPLAY_LIVE_BEFORE_ANSWER")
                if held == "hold-back":
                    raise Refused(f"check {name!r}: live pieces are joined by a subscriber that no "
                                  "round ever releases, so WZ_POLICY_REPLAY_LIVE_BEFORE_ANSWER "
                                  "hold-back would keep every frame")
        else:
            frames = _positive(check, "frames")
            if frames > MAX_FRAMES:
                raise Refused(f"check {name!r}: more than {MAX_FRAMES} frames")
            plan = [("record", payload(i, length)) for i in range(frames)]
            params["expect"] = frames
            if not isinstance(check.get("suffix"), str) or not check["suffix"]:
                raise Refused(f"check {name!r}: a replay check states its suffix")
            params["suffix"] = check["suffix"]
            params["depth"] = _positive(check, "depth", frames)
            if params["depth"] < frames:
                raise Refused(f"check {name!r}: depth {params['depth']} keeps fewer than its {frames} frames")
            _segment(check, base, out, params)
            if params["segmented"]:
                variant = "segmented"
        (out / "params").write_text("".join(f"{k} {v}\n" for k, v in params.items()), encoding="utf-8")
        (out / "plan").write_text("".join(f"{a} {p.hex()}\n" for a, p in plan), encoding="utf-8")
        (out / "peer.json").write_text(json.dumps(check.get("peer", {})), encoding="utf-8")
        rows.append(f"{name}\t{check['kind']}\t{variant}")
    (scratch / "checks.tsv").write_text("".join(r + "\n" for r in rows), encoding="utf-8")
    wz = lane.get("wz", {})
    (scratch / "wz-features").write_text(wz.get("features", "") + "\n", encoding="utf-8")
    env = dict(wz.get("build_env", {}))
    if "session_profiles" in wz:
        env[SESSION_PROFILES_ENV] = str((base / wz["session_profiles"]).resolve())
    (scratch / "wz-build-env").write_text("".join(f"{k}={v}\n" for k, v in sorted(env.items())),
                                          encoding="utf-8")
    mode = lane.get("session", {}).get("connect_mode", "client")
    (scratch / "connect-mode").write_text(mode + "\n", encoding="utf-8")
    (scratch / "party-key-wire").write_text(party_form + "\n", encoding="utf-8")
    entries = [{"id": i, "key": k} for i, k in dictionary]
    (scratch / "party-key-ids.json").write_text(json.dumps({"dictionary": entries}, indent=1) + "\n",
                                                encoding="utf-8")
    return rows


# ── the deployment's party build ────────────────────────────────────────────


@functools.cache
def key_wire_declared() -> tuple[tuple[str, ...], str]:
    """The key-wire-form policy's values and default, as the build declaration states them;
    the default is the form wz's build takes when nothing states one."""
    if str(LIB) not in sys.path:
        sys.path.insert(0, str(LIB))
    import wz_config  # scripts/lib: the one reader of the build declaration

    for policy in wz_config.load_decl()["policies"]:
        if policy.get("kconfig") == KEY_WIRE_POLICY:
            return tuple(policy["choices"]), policy["default"]
    raise Refused(f"the build declaration states no policy {KEY_WIRE_POLICY}")


@functools.cache
def profiles_declared() -> dict[str, dict[str, str]]:
    """Each profile the build declaration states, by its id, with the values it states."""
    if str(LIB) not in sys.path:
        sys.path.insert(0, str(LIB))
    import wz_config  # scripts/lib: the one reader of the build declaration

    return {profile["id"]: dict(profile["policies"]) for profile in wz_config.load_decl()["profiles"]}


def _wz_config():
    """scripts/lib's `wz_config`, the one reader of the build declaration and of its TOML."""
    if str(LIB) not in sys.path:
        sys.path.insert(0, str(LIB))
    import wz_config

    return wz_config


def read_session_profiles(path: object, base: Path, declared: dict[str, dict[str, str]]
                          ) -> dict[str, dict[str, str]]:
    """The profiles `wz.session_profiles` names, a path from the lane file's directory, by id, in
    the order wz's build declares them, with the policies each states: the `[[profile]]` rows a
    package hands its build (`SESSION_PROFILES_ENV`), which the lane hands wz's build. The path
    names a file, or a directory whose files of profiles are each file in it whose name ends in
    `.toml`, read in the byte order of their names, as wz's build reads them. Refused by name: a
    path that names neither, a directory that holds no file of profiles, a file the declaration's
    reader refuses, a file that states no profile, a row with no id, a row whose policies are not
    a table, an id of a profile of wz's core (one the declaration states or an original's), and an
    id an earlier row of any file has, as wz's build refuses each.
    """
    if not isinstance(path, str) or not path:
        raise Refused("wz.session_profiles is not a path")
    place = base / path
    if place.is_dir():
        files = sorted((entry for entry in place.iterdir()
                        if entry.is_file() and entry.name.endswith(".toml")),
                       key=lambda entry: entry.name.encode())
        if not files:
            raise Refused(f"wz.session_profiles names {path}, a directory that holds no .toml file "
                          "of profiles")
    elif place.is_file():
        files = [place]
    else:
        raise Refused(f"wz.session_profiles names {path}, which is no file or directory")
    core = set(declared) | set(_wz_config().BASE_ABI)
    out: dict[str, dict[str, str]] = {}
    where: dict[str, str] = {}
    for one in files:
        named = path if one == place else f"{path}/{one.name}"
        try:
            rows = _wz_config().read_decl_toml(one.read_text(encoding="utf-8")).get("profile", [])
        except ValueError as err:
            raise Refused(f"wz.session_profiles {named}: {err}") from err
        if not rows:
            raise Refused(f"wz.session_profiles {named} states no profile")
        for row in rows:
            ident = row.get("id")
            if not isinstance(ident, str) or not ident:
                raise Refused(f"wz.session_profiles {named}: a profile has no id")
            if ident in core:
                raise Refused(f"wz.session_profiles {named}: the profile {ident!r} is a profile of "
                              "wz's core")
            if ident in out:
                raise Refused(f"wz.session_profiles {named}: the profile {ident!r} is declared in "
                              f"{where[ident]} too")
            policies = row.get("policies", {})
            if not isinstance(policies, dict):
                raise Refused(f"wz.session_profiles {named}: the policies of {ident!r} are not a table")
            out[ident] = {str(policy): str(value) for policy, value in policies.items()}
            where[ident] = named
    return out


def lane_profiles(lane: dict, base: Path) -> dict[str, dict[str, str]]:
    """The profiles wz's build holds for the lane, by id: those the build declaration states and
    those of the file `wz.session_profiles` names, when it names one."""
    declared = profiles_declared()
    wz = lane.get("wz", {})
    if "session_profiles" not in wz:
        return declared
    return {**declared, **read_session_profiles(wz["session_profiles"], base, declared)}


def party_key_wire(lane: dict, dictionary: list[tuple[int, str]], forms: dict[str, str],
                   profiles: dict[str, dict[str, str]]) -> str:
    """The key-wire form the deployment's party is built with.

    The party is one build, and it listens in one direction of a check and dials in the
    other, so it takes the form wz's party names keys in on both sides: a side's form from
    key_ids.forms, else the session's, which is the named profile's (session.profile, one of
    `profiles`), else wz.build_env's, else the declaration's default, as wz's open composes a
    profile over the build's defaults.
    """
    values, default = key_wire_declared()
    session = lane.get("wz", {}).get("build_env", {}).get(KEY_WIRE_POLICY, default)
    if session not in values:
        raise Refused(f"wz.build_env {KEY_WIRE_POLICY} = {session!r} is not one of {', '.join(values)}")
    named = lane.get("session", {}).get("profile")
    if named is not None:
        session = profiles.get(named, {}).get("key-wire-form", session)
    listen = forms.get("listen", session)
    connect = forms.get("connect", session)
    if listen != connect:
        raise Refused(f"wz's party names keys {listen} on the listen side and {connect} on the "
                      f"connect side, but the deployment's party is one build ({PARTY_KEY_WIRE}) "
                      "that plays both sides, so the lane file states one form for both")
    if listen == "shared" and not dictionary:
        raise Refused("the key-wire form is shared, but key_ids states no dictionary for the "
                      "two parties to hold")
    return listen


def party_binding(scratch: Path) -> dict[str, str]:
    """The values the lane binds the party's variables to, as prepare wrote them."""
    return {PARTY_KEY_WIRE: (scratch / "party-key-wire").read_text(encoding="utf-8").strip(),
            PARTY_KEY_IDS: str((scratch / "party-key-ids.json").resolve())}


def _bound(name: str, value: str) -> str:
    """A bound variable's value as compared: a dictionary path resolved, a form as written."""
    if name == PARTY_KEY_IDS and value:
        return str(Path(value).resolve())
    return value


def cache_definitions(words: list[str]) -> list[tuple[str, str]]:
    """(name, value) of every cache definition among configure words: `-DNAME[:TYPE]=VALUE`,
    or `-D` followed by that as the next word."""
    out: list[tuple[str, str]] = []
    after_d = False
    for word in words:
        if after_d:
            body = word
            after_d = False
        elif word == "-D":
            after_d = True
            continue
        elif word.startswith("-D"):
            body = word[2:]
        else:
            continue
        name, sep, value = body.partition("=")
        if sep:
            out.append((name.split(":", 1)[0], value))
    return out


def party_words(binding: dict[str, str], caller: list[str]) -> list[str]:
    """The configure words the lane adds after the caller's; refused when a caller word binds
    a bound variable to another value, or would hide one the party never reads."""
    if NO_UNUSED_WARNING in caller:
        raise Refused(f"WZ_APP_PLANE_ORACLE_CMAKE_ARGS holds {NO_UNUSED_WARNING}, which would hide "
                      "a bound variable the deployment's party never reads")
    for name, value in cache_definitions(caller):
        if name in binding and _bound(name, value) != _bound(name, binding[name]):
            raise Refused(f"WZ_APP_PLANE_ORACLE_CMAKE_ARGS sets {name}={value}, but the lane file "
                          f"binds it to {binding[name]}")
    return [f"-D{PARTY_KEY_WIRE}:STRING={binding[PARTY_KEY_WIRE]}",
            f"-D{PARTY_KEY_IDS}:FILEPATH={binding[PARTY_KEY_IDS]}"]


CACHE_ENTRY = re.compile(r'^"?([A-Za-z0-9_.+/-]+)"?:([A-Z]+)=(.*)$')
UNUSED_HEAD = "Manually-specified variables were not used by the project"
VARIABLE = re.compile(r"^[A-Za-z0-9_.+/-]+$")


def cmake_cache(text: str) -> dict[str, str]:
    """A CMakeCache.txt's entries, name to value."""
    out: dict[str, str] = {}
    for line in text.splitlines():
        m = CACHE_ENTRY.match(line)
        if m:
            out[m.group(1)] = m.group(3)
    return out


def unused_variables(log: str) -> set[str]:
    """The variables a configure log says were given on the command line and never read."""
    out: set[str] = set()
    lines = log.splitlines()
    for n, line in enumerate(lines):
        if UNUSED_HEAD not in line:
            continue
        named = False
        for following in lines[n + 1:]:
            word = following.strip()
            if not word:
                if named:
                    break
                continue
            if not VARIABLE.match(word):
                break
            out.add(word)
            named = True
    return out


def readback_problem(binding: dict[str, str], cache: str, log: str) -> str | None:
    """Why the party as configured differs from the binding; None when it does not."""
    unused = unused_variables(log)
    unread = [name for name in binding if name in unused]
    if unread:
        return (f"the deployment's party project never read {', '.join(unread)}, so it is not "
                "built with the lane file's " + ", ".join(f"{n}={binding[n]}" for n in unread))
    entries = cmake_cache(cache)
    for name, want in binding.items():
        got = entries.get(name)
        if got is None:
            return f"the deployment's party cache holds no {name}, the lane file binds it to {want}"
        if _bound(name, got) != _bound(name, want):
            return (f"the deployment's party is configured with {name}={got}, the lane file binds "
                    f"it to {want}")
    return None


# ── judge ───────────────────────────────────────────────────────────────────


def transcript(path: Path) -> dict:
    """A party's transcript: its frames, pieces and arrivals, the last word it said and its
    exit status (None when the lane recorded none)."""
    t: dict = {"frames": {}, "pieces": {}, "got": [], "words": set(), "round": None, "rc": None,
               "refused": []}
    if path.is_file():
        for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
            parts = line.split(" ")
            if parts[0] == "frame" and len(parts) == 3:
                t["frames"][int(parts[1])] = parts[2].lower()
            elif parts[0] == "piece" and len(parts) == 4:
                t["pieces"][(int(parts[1]), int(parts[2]))] = parts[3].lower()
            elif parts[0] == "got" and len(parts) in (3, 4):
                t["got"].append((parts[2], parts[3].lower() if len(parts) == 4 else ""))
            elif parts[0] == "round" and len(parts) == 2:
                t["round"] = parts[1]
            elif parts[0] == "refused":
                t["refused"].append(line)
            elif parts[0]:
                t["words"].add(parts[0])
    rc_path = path.with_suffix(".rc")
    if rc_path.is_file():
        try:
            t["rc"] = int(rc_path.read_text(encoding="utf-8").strip())
        except ValueError:
            t["rc"] = None
    return t


def _plan(check_dir: Path) -> list[tuple[str, bytes]]:
    plan = []
    for line in (check_dir / "plan").read_text(encoding="utf-8").splitlines():
        action, hexed = line.split(" ")
        plan.append((action, bytes.fromhex(hexed)))
    return plan


def _params(check_dir: Path) -> dict[str, str]:
    return dict(line.split(" ", 1) for line in (check_dir / "params").read_text(encoding="utf-8").splitlines())


def _ran(t: dict, who: str) -> list[str]:
    bad = []
    if t["refused"]:
        bad.append(f"{who} refused: {t['refused'][0]}")
    if t["rc"] is None:
        bad.append(f"{who} left no exit status")
    elif t["rc"] != 0:
        bad.append(f"{who} exited {t['rc']}")
    if "done" not in t["words"]:
        bad.append(f"{who} never said done")
    return bad


def judge_check(name: str, scratch: Path) -> list[tuple[str, list[str]]]:
    """(aspect, findings) for one check; an aspect with no finding passed."""
    check_dir = scratch / "checks" / name
    params = _params(check_dir)
    plan = _plan(check_dir)
    runs = scratch / "runs" / name
    t = {d: {r: transcript(runs / d / f"{r}.out") for r in ("send", "receive")} for d in DIRECTIONS}
    out: list[tuple[str, list[str]]] = []

    ran: list[str] = []
    for d in DIRECTIONS:
        for r in ("send", "receive"):
            ran += _ran(t[d][r], f"{d} {r}")
    out.append(("ran", ran))

    frames: list[str] = []
    wz_frames = t["wz-sends"]["send"]["frames"]
    peer_frames = t["peer-sends"]["send"]["frames"]
    for who, got in (("wz", wz_frames), ("peer", peer_frames)):
        if sorted(got) != list(range(len(plan))):
            frames.append(f"{who} printed frames {sorted(got)}, the plan has {len(plan)}")
    for i in range(len(plan)):
        if i in wz_frames and i in peer_frames and wz_frames[i] != peer_frames[i]:
            frames.append(f"frame {i}: wz {wz_frames[i]} peer {peer_frames[i]}")
    out.append(("frames byte for byte", frames))

    if params["kind"] == "e2e":
        expect = arrivals(plan)
        anchors = e2e_anchors(plan)
        recv = {d: t[d]["receive"]["got"] for d in DIRECTIONS}
        count: list[str] = []
        for d in DIRECTIONS:
            if len(recv[d]) != len(expect):
                count.append(f"{d}: {len(recv[d])} arrivals, {len(expect)} published")
        out.append(("arrivals", count))
        anchor: list[str] = []
        for d in DIRECTIONS:
            for n, cls in sorted(anchors.items()):
                if n < len(recv[d]) and recv[d][n][0] != cls:
                    anchor.append(f"{d} arrival {n}: {recv[d][n][0]}, owed {cls}")
        out.append(("verdicts owed", anchor))
        cross: list[str] = []
        for n in range(min(len(recv["wz-sends"]), len(recv["peer-sends"]))):
            a, b = recv["wz-sends"][n][0], recv["peer-sends"][n][0]
            if a != b:
                cross.append(f"arrival {n}: the peer judged wz's frame {a}, wz judged the peer's {b}")
        out.append(("same verdicts both ways", cross))
        pay: list[str] = []
        for d in DIRECTIONS:
            for n, (cls, hexed) in enumerate(recv[d]):
                if n < len(expect) and expect[n][1] != "corrupt" and cls != "integrity":
                    want = plan[expect[n][0]][1].hex()
                    if hexed != want:
                        pay.append(f"{d} arrival {n}: payload {hexed}, sent {want}")
        out.append(("payloads", pay))
    else:
        answers: list[str] = []
        for d in DIRECTIONS:
            got = t[d]["receive"]["got"]
            want = [p.hex() for _, p in plan]
            if [h for _, h in got] != want:
                answers.append(f"{d}: answered {len(got)} payload(s) out of order or changed, "
                               f"{len(want)} recorded")
            for n, (cls, _) in enumerate(got):
                if cls != "intact":
                    answers.append(f"{d} answer {n}: {cls}")
            if t[d]["receive"]["round"] != "live":
                answers.append(f"{d}: the round ended {t[d]['receive']['round']}, not live")
        out.append(("answers in order", answers))
    if params.get("segmented") == "1":
        # A replay cache cuts every recorded frame (`piece <frame> <j>`); an e2e sender cuts
        # every frame it puts, in the order put (`piece <put> <j>`), a repeat or a corrupted
        # copy under a transfer number of its own.
        units = len(plan) if params["kind"] == "replay" else len(arrivals(plan))
        pieces: list[str] = []
        wz_p = t["wz-sends"]["send"]["pieces"]
        peer_p = t["peer-sends"]["send"]["pieces"]
        for who, got in (("wz", wz_p), ("peer", peer_p)):
            if {i for i, _ in got} != set(range(units)):
                pieces.append(f"{who} printed pieces of {sorted({i for i, _ in got})}, owed 0 to {units - 1}")
        for place in sorted(set(wz_p) | set(peer_p)):
            if wz_p.get(place) != peer_p.get(place):
                pieces.append(f"piece {place[0]}.{place[1]}: wz {wz_p.get(place)} peer {peer_p.get(place)}")
        out.append(("pieces byte for byte", pieces))
    return out


def judge(scratch: Path) -> int:
    rows = [r.split("\t") for r in (scratch / "checks.tsv").read_text(encoding="utf-8").splitlines() if r]
    if not rows:
        print("app-plane-oracle: no check was prepared, so nothing was judged: FAIL")
        return 1
    failed = 0
    aspects = 0
    for name, _kind, _variant in rows:
        for aspect, findings in judge_check(name, scratch):
            aspects += 1
            if findings:
                failed += 1
                print(f"check {name} {aspect}: FAIL")
                for f in findings[:12]:
                    print(f"    {f}")
                if len(findings) > 12:
                    print(f"    ... {len(findings) - 12} more")
            else:
                print(f"check {name} {aspect}: PASS")
    verdict = "PASS" if failed == 0 else "FAIL"
    print(f"app-plane-oracle: {len(rows)} check(s), {aspects} aspect(s), {failed} failed: {verdict}")
    return 0 if failed == 0 else 1


# ── selftest ────────────────────────────────────────────────────────────────

PROFILE = {"name": "selftest-frame", "fields": [{"name": "counter", "bytes": 1}]}


def _lane(**over) -> dict:
    lane = {
        "checks": [
            {"name": "small", "kind": "e2e", "key": "lane/small", "profile": PROFILE, "values": {},
             "payload_len": 3, "skip_beyond_gap": 2},
            {"name": "answers", "kind": "replay", "key": "lane/answers", "suffix": "/ask",
             "profile": PROFILE, "values": {}, "payload_len": 5, "frames": 3,
             "segment": {"profile": {"name": "selftest-pieces"}, "values": {}, "chunk_bytes": 2}},
            {"name": "pieced", "kind": "e2e", "key": "lane/pieced", "profile": PROFILE, "values": {},
             "payload_len": 9, "skip_beyond_gap": 1,
             "segment": {"profile": {"name": "selftest-pieces"}, "values": {}, "chunk_bytes": 4}},
        ]
    }
    lane.update(over)
    return lane


# A file of session profiles as a package hands its build: one profile whose key wire is shared.
SELFTEST_PROFILES = """[[profile]]
id = "selftest-shared"
help = '''
A profile of the selftest whose keys go on the wire by the shared dictionary.
'''

[profile.policies]
key-wire-form = "shared"
"""

KEY_IDS = {"dictionary": [{"id": 7, "key": "lane/small"}, {"id": 9, "key": "lane/pieced"}],
           "forms": {"connect": "shared"}}


def _keyed(key_ids: object) -> dict:
    """The selftest lane with a dictionary, in a build that has one."""
    return _lane(wz={"features": "shared-key-ids"}, key_ids=key_ids)


def _fake_frame(i: int, p: bytes) -> str:
    return (bytes([i & 0xFF]) + p).hex()


def _perfect(scratch: Path) -> None:
    """The transcripts of a pair of implementations that agree in everything."""
    for name, kind, _ in (r.split("\t") for r in (scratch / "checks.tsv").read_text().splitlines()):
        plan = _plan(scratch / "checks" / name)
        segmented = _params(scratch / "checks" / name).get("segmented") == "1"
        for d in DIRECTIONS:
            run = scratch / "runs" / name / d
            run.mkdir(parents=True, exist_ok=True)
            send = [f"frame {i} {_fake_frame(i, p)}" for i, (_, p) in enumerate(plan)]
            if segmented and kind == "e2e":
                send += [f"piece {u} {j} {u:02x}{j:02x}" for u in range(len(arrivals(plan))) for j in range(2)]
            if kind == "replay":
                if segmented:
                    send += [f"piece {i} 0 {_fake_frame(i, p)[:4]}" for i, (_, p) in enumerate(plan)]
                recv = [f"got {n} intact {p.hex()}" for n, (_, p) in enumerate(plan)] + ["round live"]
            else:
                anchors = e2e_anchors(plan)
                recv = []
                for n, (i, what) in enumerate(arrivals(plan)):
                    cls = anchors.get(n, "intact")
                    shown = plan[i][1].hex() if what != "corrupt" else "00"
                    recv.append(f"got {n} {cls} {shown}")
            (run / "send.out").write_text("\n".join(send + ["ready", "done"]) + "\n")
            (run / "receive.out").write_text("\n".join(["ready"] + recv + ["done"]) + "\n")
            (run / "send.rc").write_text("0\n")
            (run / "receive.rc").write_text("0\n")


def _edit(path: Path, old: str, new: str) -> None:
    text = path.read_text()
    assert old in text, (path, old)
    path.write_text(text.replace(old, new, 1))


def selftest() -> int:
    failures = []

    def expect(label: str, cond: bool) -> None:
        if not cond:
            failures.append(label)

    plan = e2e_plan(2, 3)
    expect("the plan holds the declared run", [a for a, _ in plan].count("hold") == 4)
    expect("eleven arrivals", len(arrivals(plan)) == 11)
    anchors = e2e_anchors(plan)
    expect("the repeat is owed counter", anchors.get(3) == "counter")
    expect("the frame after the run is owed counter", anchors.get(5) == "counter")
    expect("the corrupted copy is owed integrity", anchors.get(8) == "integrity")
    expect("the single gap is compared only", 4 not in anchors)
    expect("payloads differ frame to frame", payload(0, 4) != payload(1, 4))

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        lane_file = root / "lane.json"

        def refused(lane: object, why: str) -> None:
            lane_file.write_text(json.dumps(lane))
            try:
                prepare(lane_file, root / "s")
            except Refused:
                return
            failures.append(f"not refused: {why}")

        refused({"checks": []}, "no check")
        refused({"checks": [{"name": "x", "kind": "pubsub", "key": "k"}]}, "an unknown kind")
        refused(_lane(checks=[_lane()["checks"][0], _lane()["checks"][0]]), "a name twice")
        refused(_lane(checks=[dict(_lane()["checks"][0], name="Bad Name")]), "a name not a word")
        refused(_lane(checks=[dict(_lane()["checks"][0], key="")]), "no key")
        refused(_lane(checks=[dict(_lane()["checks"][0], payload_len=0)]), "an empty payload")
        refused(_lane(checks=[dict(_lane()["checks"][0], skip_beyond_gap=0)]), "no run past the gap")
        refused(_lane(checks=[dict(_lane()["checks"][0], skip_beyond_gap=400)]), "too many frames")
        refused(_lane(checks=[dict(_lane()["checks"][0], profile="missing.json")]), "a profile path missing")
        refused(_lane(checks=[{k: v for k, v in _lane()["checks"][1].items() if k != "suffix"}]), "no suffix")
        refused(_lane(checks=[dict(_lane()["checks"][1], depth=2)]), "a depth below the frames")
        refused(_lane(checks=[dict(_lane()["checks"][1], segment={"profile": {}, "values": {}})]),
                "a segment without chunk_bytes")
        refused(_lane(wz={"build_env": {"PATH": "/x"}}), "a build_env outside the policies and limits")
        refused(_lane(wz={"build_env": {SHAPE_POLICY: "segmented"}}), "the reply shape in build_env")
        refused(_lane(session="peer"), "a session that is not an object")
        refused(_lane(checks=[dict(_lane()["checks"][2], segment={"profile": {}, "values": {}})]),
                "an e2e segment without chunk_bytes")
        refused(_lane(wz={"build_env": {"WZ_POLICY_REPLAY_LIVE_BEFORE_ANSWER": "hold-back"}}),
                "an e2e segment under hold-back")
        refused(_lane(key_ids=KEY_IDS), "a dictionary for a build without shared-key-ids")
        refused(_keyed([]), "key_ids that is not an object")
        refused(_keyed({"dictionary": []}), "an empty dictionary")
        refused(_keyed({"dictionary": [{"id": 0, "key": "a/b"}]}), "id 0")
        refused(_keyed({"dictionary": [{"id": 65536, "key": "a/b"}]}), "an id past 16 bits")
        refused(_keyed({"dictionary": [{"id": True, "key": "a/b"}]}), "an id that is a boolean")
        refused(_keyed({"dictionary": [{"id": 3}]}), "an entry with no key")
        refused(_keyed({"dictionary": [{"id": 3, "key": "a/b"}, {"id": 3, "key": "a/c"}]}), "an id twice")
        refused(_keyed({"dictionary": [{"id": 3, "key": "a/b"}, {"id": 4, "key": "a/b"}]}), "a key twice")
        for bad in ("", "/a", "a/", "a//b", "a/**/**", "a/**/*", "$*", "a/b*", "a/$b", "a#b", "a?b",
                    "a b", "a/$*$*"):
            refused(_keyed({"dictionary": [{"id": 3, "key": bad}]}), f"the key {bad!r}")
        refused(_keyed(dict(KEY_IDS, forms={"router": "shared"})), "a form for no side")
        refused(_keyed(dict(KEY_IDS, forms={"listen": "compact"})), "a form the policy has no value of")
        refused(_keyed(dict(KEY_IDS, forms="shared")), "forms that is not an object")
        for good in ("a/b", "a/*/c", "a/**", "*/**", "a$*b/c", "**"):
            expect(f"the canonical key {good!r} is read", key_problem(good) is None)
        refused(_keyed(dict(KEY_IDS, forms={"listen": "shared", "connect": "literal"})),
                "the two sides in two forms, for a party that is one build")
        refused(_lane(wz={"build_env": {KEY_WIRE_POLICY: "compact"}}), "a session form the policy has no value of")
        refused(_lane(wz={"build_env": {KEY_WIRE_POLICY: "shared"}}), "the shared form with no dictionary")
        refused(_lane(wz={"features": "a b"}), "features not a comma list")
        refused(_lane(session={"connect_mode": "router"}), "an unknown connect mode")
        documented = {"features": "config-document"}
        refused(_lane(session={"owned_address": "127.0.0.1"}),
                "an own address for a build without config-document")
        for bad in ("127.0.0", "127.0.0.256", "127.000.0.1", "0.0.0.0", "239.1.2.3",
                    "255.255.255.255", 2130706433):
            refused(_lane(wz=documented, session={"owned_address": bad}), f"the own address {bad!r}")
        refused(_lane(wz={"build_env": {ZID_POLICY: "address-ports"}}),
                "a zid derived from an address the dialling party does not state")
        lane_file.write_text(json.dumps(_lane(wz=dict(documented, build_env={ZID_POLICY: "address-ports"}),
                                              session={"owned_address": "127.0.0.1"})))
        prepare(lane_file, root / "derived")
        lane_file.write_text(json.dumps(_lane(wz=documented, session={"owned_address": "127.0.0.1"})))
        prepare(lane_file, root / "owned")
        expect("the own address reaches every check's params", all(
            _params(root / "owned" / "checks" / n).get("owned_address") == "127.0.0.1"
            for n in ("small", "answers", "pieced")))

        # A profile wz's party names: refused without the document door and when the build
        # holds no such profile; its key-wire form is the session's, over the build's. The build
        # holds the declaration's profiles and those of the file wz.session_profiles names.
        refused(_lane(session={"profile": "standard"}), "a profile for a build without config-document")
        refused(_lane(wz=documented, session={"profile": "no-such-profile"}), "a profile the build lacks")
        refused(_lane(wz=documented, session={"profile": 1}), "a profile that is not a string")
        expect("the declaration states the standard profile", "standard" in profiles_declared())
        (root / "profiles.toml").write_text(SELFTEST_PROFILES)
        (root / "standard.toml").write_text('[[profile]]\nid = "standard"\n')
        (root / "empty.toml").write_text("# no profile\n")
        (root / "unread.toml").write_text("[[profile]]\nid = \"x\"\nwhat is this\n")
        keyed = {"features": "config-document,shared-key-ids"}
        filed = dict(keyed, session_profiles="profiles.toml")
        refused(_lane(wz=keyed, session={"profile": "selftest-shared"}),
                "a profile neither the declaration nor a file of the lane states")
        refused(_lane(wz=dict(keyed, session_profiles="missing.toml")), "a profiles file that is not there")
        refused(_lane(wz=dict(keyed, session_profiles=7)), "a profiles file that is not a path")
        refused(_lane(wz=dict(keyed, session_profiles="standard.toml")), "a declared profile's id again")
        refused(_lane(wz=dict(keyed, session_profiles="empty.toml")), "a profiles file that states none")
        refused(_lane(wz=dict(keyed, session_profiles="unread.toml")), "a profiles file the reader refuses")
        (root / "original.toml").write_text('[[profile]]\nid = "zenoh-pico"\n')
        refused(_lane(wz=dict(keyed, session_profiles="original.toml")), "an original's profile id")
        (root / "profiles.d").mkdir()
        (root / "profiles.d" / "b.toml").write_text(
            '[[profile]]\nid = "selftest-b"\n[profile.policies]\nkey-wire-form = "declared"\n')
        (root / "profiles.d" / "a.toml").write_text(SELFTEST_PROFILES)
        (root / "profiles.d" / "notes.md").write_text("not a file of profiles\n")
        expect("a directory's files of profiles are read in the byte order of their names",
               list(lane_profiles(_lane(wz=dict(keyed, session_profiles="profiles.d")), root))[-2:]
               == ["selftest-shared", "selftest-b"])
        (root / "twice.d").mkdir()
        (root / "twice.d" / "a.toml").write_text(SELFTEST_PROFILES)
        (root / "twice.d" / "b.toml").write_text(SELFTEST_PROFILES)
        refused(_lane(wz=dict(keyed, session_profiles="twice.d")), "a profile two files declare")
        (root / "none.d").mkdir()
        (root / "none.d" / "notes.md").write_text("not a file of profiles\n")
        refused(_lane(wz=dict(keyed, session_profiles="none.d")), "a directory with no file of profiles")
        refused(_lane(wz=filed, session={"profile": "selftest-shared"}),
                "a profile whose key wire is shared, with no dictionary")
        lane_file.write_text(json.dumps(_lane(
            wz=filed, session={"profile": "selftest-shared", "owned_address": "127.0.0.1"},
            key_ids={"dictionary": KEY_IDS["dictionary"]})))
        prepare(lane_file, root / "fixed")
        expect("the profile reaches every check's params", all(
            _params(root / "fixed" / "checks" / n).get("profile") == "selftest-shared"
            for n in ("small", "answers", "pieced")))
        expect("the profile's key wire binds the party",
               (root / "fixed" / "party-key-wire").read_text() == "shared\n")
        expect("the build is handed the profiles file",
               (root / "fixed" / "wz-build-env").read_text()
               == f"{SESSION_PROFILES_ENV}={(root / 'profiles.toml').resolve()}\n")
        expect("the profile's key wire is the session's over the build's",
               party_key_wire(_lane(wz={"build_env": {KEY_WIRE_POLICY: "literal"}},
                                    session={"profile": "selftest-shared"}),
                              [(7, "lane/small")], {},
                              lane_profiles(_lane(wz=filed), root)) == "shared")

        lane_file.write_text(json.dumps(_lane(wz={"features": "message-catalog,shared-key-ids",
                                                    "build_env": {"WZ_POLICY_X": "on",
                                                                  KEY_WIRE_POLICY: "shared"}},
                                              key_ids=KEY_IDS)))
        scratch = root / "s"
        rows = prepare(lane_file, scratch)
        expect("three checks prepared", rows == ["small\te2e\tframe", "answers\treplay\tsegmented",
                                                 "pieced\te2e\tsegmented"])
        expect("the build env is written", (scratch / "wz-build-env").read_text()
               == f"{KEY_WIRE_POLICY}=shared\nWZ_POLICY_X=on\n")
        params = _params(scratch / "checks" / "answers")
        expect("the replay params", params.get("segmented") == "1" and params.get("chunk_bytes") == "2"
               and params.get("suffix") == "/ask" and params.get("expect") == "3")
        small_params = _params(scratch / "checks" / "small")
        expect("the e2e expect", small_params.get("expect") == "11")
        expect("an e2e check without a segment is not segmented", small_params.get("segmented") == "0")
        pieced = _params(scratch / "checks" / "pieced")
        expect("an e2e segment's params", pieced.get("segmented") == "1" and pieced.get("chunk_bytes") == "4"
               and pieced.get("suffix") == "/lane-no-cache" and pieced.get("depth") == "1"
               and (scratch / "checks" / "pieced" / "segment-profile.json").is_file())
        expect("the dictionary is in every check", all(
            (scratch / "checks" / n / "key-ids").read_text() == "7 lane/small\n9 lane/pieced\n"
            for n in ("small", "answers", "pieced")))
        expect("the stated form reaches the params", small_params.get("key_form_connect") == "shared"
               and "key_form_listen" not in small_params)
        lane_file.write_text(json.dumps(_lane()))
        prepare(lane_file, root / "plain")
        expect("no dictionary, no key-ids file", not (root / "plain" / "checks" / "small" / "key-ids").exists())
        expect("no own address, no param", "owned_address" not in _params(root / "plain" / "checks" / "small"))
        expect("no profile, no param", "profile" not in _params(root / "plain" / "checks" / "small"))

        # The deployment's party: its key wire and dictionary bound to the lane file's.
        values, default = key_wire_declared()
        for form in values:
            try:
                read_key_ids(dict(KEY_IDS, forms={"listen": form}), "shared-key-ids")
            except Refused as err:
                failures.append(f"the policy's form {form!r} is refused for a side: {err}")
        expect("the declaration's default is one of its forms", default in values)
        expect("nothing stated: the party takes the declaration's default",
               (root / "plain" / "party-key-wire").read_text() == default + "\n")
        expect("no dictionary: the party is handed an empty one",
               json.loads((root / "plain" / "party-key-ids.json").read_text()) == {"dictionary": []})
        expect("a side not stated takes the session's form, and both govern the party",
               (scratch / "party-key-wire").read_text() == "shared\n")
        expect("the party's dictionary is the lane file's",
               json.loads((scratch / "party-key-ids.json").read_text()) == {"dictionary": KEY_IDS["dictionary"]})
        expect("the sides' form over the session's", party_key_wire(
            _lane(wz={"build_env": {KEY_WIRE_POLICY: "shared"}}), [(7, "lane/small")],
            {"listen": "literal", "connect": "literal"}, profiles_declared()) == "literal")

        binding = party_binding(scratch)
        ids_path = str((scratch / "party-key-ids.json").resolve())
        expect("the lane's configure words", party_words(binding, []) == [
            f"-D{PARTY_KEY_WIRE}:STRING=shared", f"-D{PARTY_KEY_IDS}:FILEPATH={ids_path}"])
        expect("caller words that agree or bind nothing pass", len(party_words(
            binding, ["-DOTHER=1", f"-D{PARTY_KEY_WIRE}=shared", "-G", "Ninja"])) == 2)

        def words_refused(caller: list[str], why: str, *named: str) -> None:
            try:
                party_words(binding, caller)
            except Refused as err:
                if not all(n in str(err) for n in named):
                    failures.append(f"refused without naming {named}: {why}")
                return
            failures.append(f"not refused: {why}")

        words_refused([f"-D{PARTY_KEY_WIRE}=literal"], "a caller key wire against the lane file's",
                      "literal", "shared")
        words_refused(["-D", f"{PARTY_KEY_WIRE}:STRING=literal"], "the same as two words", "literal", "shared")
        words_refused([f"-D{PARTY_KEY_IDS}=/elsewhere/ids.json"], "a caller dictionary",
                      "/elsewhere/ids.json", ids_path)
        words_refused([NO_UNUSED_WARNING], "a word that hides an unread variable", NO_UNUSED_WARNING)

        cache = (f"// a comment\n{PARTY_KEY_WIRE}:STRING=shared\n{PARTY_KEY_IDS}:FILEPATH={ids_path}\n"
                 "CMAKE_BUILD_TYPE:STRING=\n")
        log = "-- Configuring done\n-- Generating done\n"
        unused = ("CMake Warning:\n  Manually-specified variables were not used by the project:\n\n"
                  f"    {PARTY_KEY_IDS}\n\n\n-- Generating done\n")
        expect("a party configured as bound is read back", readback_problem(binding, cache, log) is None)
        expect("an unread variable outside the binding is not the lane's",
               readback_problem(binding, cache, unused.replace(PARTY_KEY_IDS, "SOME_OTHER")) is None)

        def misread(label: str, cache_text: str, log_text: str, *named: str) -> None:
            problem = readback_problem(binding, cache_text, log_text)
            if problem is None or not all(n in problem for n in named):
                failures.append(f"not refused naming {named}: {label}")

        misread("a party configured literal", cache.replace("STRING=shared", "STRING=literal"), log,
                "literal", "shared")
        misread("a party holding another dictionary", cache.replace(ids_path, "/elsewhere/ids.json"), log,
                "/elsewhere/ids.json", ids_path)
        misread("no key wire in the cache", cache.replace(f"{PARTY_KEY_WIRE}:STRING=shared\n", ""), log,
                PARTY_KEY_WIRE, "shared")
        misread("a party that never reads the dictionary", cache, unused, PARTY_KEY_IDS, ids_path)

        _perfect(scratch)
        expect("a pair that agrees passes", judge(scratch) == 0)

        def red(label: str, path: Path, old: str, new: str) -> None:
            _edit(path, old, new)
            if judge(scratch) == 0:
                failures.append(f"not red: {label}")
            _edit(path, new, old)

        small = scratch / "runs" / "small"
        answers = scratch / "runs" / "answers"
        first = _fake_frame(0, _plan(scratch / "checks" / "small")[0][1])
        red("one frame byte differs", small / "peer-sends" / "send.out", f"frame 0 {first}",
            f"frame 0 ff{first[2:]}")
        red("a party exits non-zero", small / "wz-sends" / "send.rc", "0", "1")
        red("a party never says done", small / "peer-sends" / "receive.out", "done", "sent")
        red("one side judges differently", small / "peer-sends" / "receive.out", "got 4 intact",
            "got 4 counter")
        red("both sides miss the repeat", small / "wz-sends" / "receive.out", "got 3 counter", "got 3 intact")
        red("an arrival is missing", small / "wz-sends" / "receive.out", "got 10 intact", "late 10 intact")
        red("a payload is changed", small / "wz-sends" / "receive.out",
            f"got 0 intact {_plan(scratch / 'checks' / 'small')[0][1].hex()}", "got 0 intact 0000")
        red("an answer is not intact", answers / "wz-sends" / "receive.out", "got 1 intact", "got 1 counter")
        red("the round was abandoned", answers / "peer-sends" / "receive.out", "round live", "round abandoned")
        a0 = _plan(scratch / "checks" / "answers")[0][1].hex()
        a1 = _plan(scratch / "checks" / "answers")[1][1].hex()
        path = answers / "peer-sends" / "receive.out"
        text = path.read_text()
        path.write_text(text.replace(f"got 0 intact {a0}", "SWAP").replace(f"got 1 intact {a1}", f"got 0 intact {a0}")
                        .replace("SWAP", f"got 1 intact {a1}"))
        if judge(scratch) == 0:
            failures.append("not red: answers out of order")
        path.write_text(text)
        piece = _fake_frame(1, _plan(scratch / "checks" / "answers")[1][1])[:4]
        red("a piece differs", answers / "peer-sends" / "send.out", f"piece 1 0 {piece}", "piece 1 0 ffff")
        pieced_run = scratch / "runs" / "pieced"
        red("a live piece differs", pieced_run / "wz-sends" / "send.out", "piece 3 1 0301", "piece 3 1 ffff")
        red("a piece one side never cut", pieced_run / "peer-sends" / "send.out", "piece 10 0 0a00",
            "spare 10 0 0a00")
        expect("restored pair passes again", judge(scratch) == 0)

    for f in failures:
        print(f"oracle selftest FAIL: {f}")
    print(f"oracle selftest: {'PASS' if not failures else 'FAIL'} ({len(failures)} failure(s))")
    return 0 if not failures else 1


def main(argv: list[str]) -> int:
    if argv[1:] == ["--selftest"]:
        return selftest()
    if len(argv) == 4 and argv[1] == "prepare":
        try:
            for row in prepare(Path(argv[2]), Path(argv[3])):
                print(f"prepared {row}")
        except Refused as err:
            print(f"app-plane-oracle: the lane file is refused: {err}")
            return 2
        return 0
    if len(argv) == 3 and argv[1] == "judge":
        return judge(Path(argv[2]))
    if len(argv) >= 3 and argv[1] == "party-words":
        scratch = Path(argv[2])
        try:
            words = party_words(party_binding(scratch), argv[3:])
        except Refused as err:
            print(f"app-plane-oracle: the deployment's party's configure is refused: {err}")
            return 2
        (scratch / "party-words").write_text("".join(w + "\n" for w in words), encoding="utf-8")
        return 0
    if len(argv) == 5 and argv[1] == "party-readback":
        scratch, cache, log = Path(argv[2]), Path(argv[3]) / "CMakeCache.txt", Path(argv[4])
        binding = party_binding(scratch)
        problem = readback_problem(
            binding,
            cache.read_text(encoding="utf-8", errors="replace") if cache.is_file() else "",
            log.read_text(encoding="utf-8", errors="replace") if log.is_file() else "")
        if problem is not None:
            print(f"app-plane-oracle: the deployment's party is refused before any exchange: {problem}")
            return 2
        print(f"app-plane-oracle: the deployment's party is configured with {PARTY_KEY_WIRE}="
              f"{binding[PARTY_KEY_WIRE]} and the lane file's dictionary")
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
