#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

"""R3573 (no register item) -- the node declaration of `docs/target-build-contract.md` section 5b:
one file per node that says which endpoints it dials, which entities it declares and which budgets
it runs on, held to what the target profile can build.

    wz_node.py --check                  every deploy/nodes/*.toml validates for its target and its
                                        deploy/nodes/generated/<id>.rs is current
    wz_node.py --write                  write those generated files
    wz_node.py --emit ID                print the generated `declared.rs` of the node ID
    wz_node.py --env ID                 print `WZ_LIMIT_<NAME>=<value>` for the budgets the node states
                                        and `WZ_POLICY_<NAME>=<value>` for the policies it states
    wz_node.py --emit-c ID|FILE --library PATH
                                        print the C header of the node's session on the C ABI
                                        (docs/design/node-c-header.md): its config, what it
                                        declares asserted against the build's ZEXT_LIMIT_*, the
                                        memory the library's plan of it asks (zext_config_get_plan
                                        of the library, loaded on this host) with static storage
                                        for it, and its closed key set; a library this host cannot
                                        load and a plan with a violation are refused
    wz_node.py --emit-c ID|FILE --record PATH
                                        the same from the plan record (.wz_plan_record) of a library
                                        archive or a linked ELF image built for another target,
                                        which nothing runs
    wz_node.py --validate FILE          validate a declaration that is not in the registry (`<id>.toml`)
    wz_node.py --vocabulary TARGET      print, as JSON, what the target builds: the declaration schema,
                                        each word's keys and bounds, the budgets and the policies
    wz_node.py --zid-of PEM             print the zid the key of a certificate (the first of a chain)
                                        or a public key names, as zenoh spells it: the zid a node
                                        provisioned with that identity proves (`[identity]`); the
                                        files are made on the device by the node's executable,
                                        `--make-identity <certificate> <private_key>`, which prints
                                        the certificate and never overwrites either file; a client
                                        makes its own the same way with the C library's
                                        `wz_capi_c_identity_make`, which answers this zid
    wz_node.py --selftest

A node is a declaration and not an argument vector. This module is the first half of turning one
into an executable: it reads the file, refuses what it cannot hold to the target, and generates the
constants the node's code reads. `--emit` prints them; `--write` writes the copy the tree tracks
under `deploy/nodes/generated/`, which the image gates build and `--check` holds current. It does
not build the node.

## What a declaration may say

    [node]                     id (the file's name), help, target
    [[endpoint]]               every locator's address is "<a.b.c.d>" or a bracketed IPv6 "[<ipv6>]";
                               role = "dial", locator = "<scheme>/<a.b.c.d>:<port>" (a router it dials);
                               role = "listen", locator = "tcp/<a.b.c.d>:<port>" or "tls/..." and
                               accepts = N (the port it takes connections on, and how many sessions
                               of them it holds at once; a node that listens presents itself to them
                               as a peer, and over `tls` knows each by the zid its key proved);
                               role = "multicast", locator = "udp/<group>:<port>", members = N and
                               an optional ttl (a group the node is a member of, which carries
                               publishers and subscriptions: the literal Put is all its outbound
                               vocabulary has without an allocator) and keep_alive = N (the
                               keepalives the group sends in a lease);
                               a dial, a listen and a multicast endpoint may state sn_resolution =
                               "bits-8", "bits-16", "bits-32" or "bits-64" (the width of the
                               sequence numbers its link offers; "session", the default, is the
                               node's `sn-resolution` policy); the node's C session carries
                               sn_resolution and keep_alive, which the target's image refuses;
                               role = "peer", zid = "<lowercase hex>" and locator = "tls/<a.b.c.d>:<port>"
                               (a node it holds by its zid from its first tick, decision D7 of
                               docs/session-lifecycle-intent.md: the third transport, where the
                               build declares the peers and no verb asks for them; the locator is a
                               hint, every dial is made for the zid, and only a secure channel proves
                               the answer is the node, so it is `tls`; each peer raises MAX_PEER_NODES
                               when the declaration states none);
                               role = "commander", zid = "<lowercase hex>" and verbs = "<verb>[,<verb>]"
                               (a node whose key proved this zid may command these lifecycle verbs of
                               this node in band, decision D12 of docs/session-lifecycle-intent.md:
                               open, close, reset or status, each a list of its own, empty unless
                               stated, and no wildcard; a commander is a zid a key proved, so the
                               node must have a secure channel, a `tls` router, peer or listener;
                               the zid is the link's, one hop, so through a router it is the
                               router's)
    [[entity]]               kind = "queryable", key, and document_bytes (a fixed document) or
                               from = "<subscriber key>" (the latest sample of that subscription);
                               kind = "subscriber", key, sample_bytes (the payload bytes it keeps);
                               kind = "publisher", key, WHEN and WHAT (a stream of puts on that key,
                               the workload of docs/target-build-contract.md 5c in the driver's own
                               words): WHEN is period_ms or rate_per_s (a decimal written as a
                               string) under arrivals = "periodic" (the default), "poisson" (with
                               an arrival_seed) or "burst" (with burst, the puts of each); WHAT is
                               document_bytes (the same document every put) or payload_bytes with
                               a fill ("counter", the default, "zero" or "seeded" with a seed),
                               made for each put from its sequence number;
                               kind = "querier", key, period_ms, timeout_ms, reply_bytes (it asks
                               that key every period and keeps the latest reply; a queryable's
                               from may name its key);
                               kind = "liveliness-token", key (a literal, declared on every
                               session and kept by the router for as long as it lasts);
                               kind = "replay", key, and the driver's timing ("declared", the
                               default, or "capture"), gap_ms, speed (a decimal written as a string)
                               and max_gap_ms (a recorded sequence put on each session from the
                               moment it is established)
    [[sample]]               replay = "<replay key>", text or hex (the bytes as recorded), an
                               optional key (the replay's when none), captured_at_ms, and a mutation
                               ("none", the default; "flip_bit" with at_bit; "truncate" with keep;
                               "extend" with count and seed; "scramble" with seed)
    [limits]                   <LIMIT_ID> = <integer>, any limit `deploy/wz-config.toml` declares
    [policy]                   <policy-id> = "<value>", any policy `deploy/wz-config.toml` declares
                               (`"on"` or `"off"` for a bool, one of its choices otherwise): the
                               behaviour the node is built with where upstream's is not the one it
                               wants; a policy left out is upstream's
    [identity]                 certificate = "<absolute path>" and private_key = "<absolute path>":
                               the files of the node's certificate chain and its private key, PEM,
                               provisioned to the device and read when it starts (a key the group
                               or others may read is refused); the node's zid is the one that key
                               names, which `--zid-of` prints before the node runs. Without it a
                               node with a secure channel makes its own key when it starts

## What it refuses, and why that is an exit and not a skip

The vocabulary is wider than any one target can build: a declaration may name a listening endpoint
over a scheme a target has no listener for, a group over a scheme that is not UDP, a publisher, a
subscriber, a liveliness token or a querier on a node that has a group. A target states which
of those it builds (`TARGETS`), and a word it does not build is REFUSED with the target's reason,
never dropped: a node that silently lost its subscriber would run and be wrong. A word outside the
vocabulary is refused as a typo. A budget the target cannot give, a key longer than the key limit,
more queryables than the registry holds and a document longer than the node's storage are refused
by name.

## The registry and a declaration given as a file

A declaration states `schema = 1` at its top: the number of this contract, which a reader refuses
when it does not know it. `deploy/nodes/` is the registry: the declarations this tree builds on every
round (the image gates, the lanes), each with its generated file tracked and held current. A
declaration need not be registered to be built: a consumer that makes one node per graph gives the
file (`wz_package.py --node-file`), which is validated exactly as a registered one and generated into
the build's own directory (`resolve_file`). What makes either correct is the vocabulary, not the
registry: each word is a behaviour with its generator rule, its `const` assertions, its link-gate
proof and its witness, and a declaration is a combination the validator and the node's assertions
hold. `--vocabulary` prints what a target builds from the same tables `validate` reads.

## What it does not do

It does not build the node: `wz_package.py --node ID` (or `--node-file`) does (section 5b), through `resolve`, which
hands it the validated declaration, the generated file that is current, the features and budgets
the build takes and what the endpoints ask of a device. A declaration is held to the budgets of the
image the node is built in (`image_limits`: the `WZ_LIMIT_*` of that package's cargo config), and
what it states overrides them. The digest in the generated file is the SHA-256 of the declaration's
bytes, so any edit of the file, a comment included, makes the generated copy stale until `--write`.
The only target is `slot`, the per-session fixed-memory profile (`wz_session_mcu::slot_node`), whose
node holds one dialled session and up to its `accepts` sessions a peer opened, and answers queries
from documents; the heap runtime is not a target here.
"""

from __future__ import annotations

import base64
import ctypes
import hashlib
import ipaddress
import json
import pathlib
import re
import struct
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import wz_config  # noqa: E402
import wz_key_set  # noqa: E402

# `key_problem` and `rust_string` moved to `wz_keyexpr.py`, which `wz_key_set.py` shares; they stay
# names of this module, which its selftest and `wz_package.py` read.
from wz_keyexpr import ZID_RE, key_problem, rust_string  # noqa: E402,F401

ROOT = pathlib.Path(__file__).resolve().parents[2]
NODES = ROOT / "deploy" / "nodes"

# The schema of a declaration: the number a declaration states as its top-level `schema`. A reader
# refuses a number it does not know; a key is never given another meaning within one number, and a
# change a declaration written for the previous number cannot survive moves it.
DECLARATION_SCHEMA = 1

# The shape of what `--vocabulary` prints, as `vocabulary_schema`: a number apart from the
# declaration's, because the JSON a consumer parses can change shape while the declarations it
# describes stay readable. It moves when a reader of the previous shape would misread the new one
# (a field that changes type or meaning, or goes); a field added beside the others does not move it.
# A reader refuses a number it does not know, so a mismatch stops and names both numbers.
#   1: the first shape (`one_of` a list of keys; integer, key and locator values).
#   2: Round 3729: `one_of` a list of groups of keys, values `word` (`choices`, `default`) and
#      `rate` (`min_gap_ns`, `max_gap_ns`), a key's `with` condition, a kind's `group_refused_keys`.
#      Added beside it since (the number stays): the `replay` kind, the `samples` section, the values
#      `decimal`, `text` and `hex`, and a `with` that lists its values (`in`).
#   3: the value `verbs` became `words` (`choices`, each with its line in `means`), and an endpoint
#      role states the `conditions` the validator holds it to, each naming the text of its refusal.
#      Added beside it since (the number stays): the `identity` section (its keys, what it requires,
#      the rule of its zid and the tool that computes it), and the `verdicts` section (the line a
#      querier of a lifecycle verb says of each reply, the words of each verb, what each means and
#      the sentences of a refusal), and a querier's form of a lifecycle verb (`verb`, `of`, `about`,
#      `whatami`, `generation`, `mode`, one of `key` and `verb`) with the key the generator makes
#      (`verdicts.key`), and the `control` section (the words of `[node] control`, each built or
#      refused, with the lines a channel takes and what it writes on each stream), and an endpoint
#      role's `image_refused_keys` (the keys the target's image refuses, with why, that the node's
#      C session carries).
VOCABULARY_SCHEMA = 3

# The shape of each word of the vocabulary: the keys it takes and the value of each. An integer's
# bounds are numbers or the name of the target's field that holds the number, so the shape is stated
# once and each target states its own numbers. `validate` reads this table for which keys a word may
# have and the range of each integer, and `vocabulary` prints it resolved against a target, so what a
# consumer is told a target builds and what the target accepts are one statement.
#   value: `locator` (<scheme>/<a.b.c.d>:<port>), `zid` (lowercase hex), `key-expression` (a key or a
#   pattern, held to MAX_KEYEXPR_BYTES), `key` (a literal key: no `*`, no `$`), `cell-key` (the key
#   of a subscriber or a querier of the same node), `peer-zid` (the zid of one of the node's `peer`
#   endpoints), `about` (a zid, or `self` for the node's own, which the node puts in the key when it
#   runs), `integer` (from `min` to `max`), `word` (one of
#   `choices`), `words` (a comma-separated list of `choices`, at least one, each with its line in
#   `means`; no word stands for all of them), `rate` (a positive decimal of puts a second written as a string, whose gap is from
#   `min_gap_ns` to `max_gap_ns`).
#   with: a key read only when another key of the word is stated (`{"key": K}`) or has a value
#   (`{"key": K, "value": V}`, a word's default counting as stated); `required` is then "required
#   exactly when that holds", and the key stated when it does not hold is refused.
#   one_of: groups of keys of which a word states exactly one each.
def _key(value: str, required: bool = True) -> dict:
    return {"value": value, "required": required}


def _int(low: int, high: int | str, required: bool = True, default: int | None = None) -> dict:
    spec = {"value": "integer", "required": required, "min": low, "max": high}
    if default is not None:
        spec["default"] = default
    return spec


def _word(choices: tuple[str, ...], default: str) -> dict:
    return {"value": "word", "required": False, "choices": list(choices), "default": default}


def _words(means: dict[str, str]) -> dict:
    return {"value": "words", "required": True, "choices": list(means), "means": dict(means)}


def _rate(min_gap: int | str, max_gap: int | str) -> dict:
    return {"value": "rate", "required": False, "min_gap_ns": min_gap, "max_gap_ns": max_gap}


def _decimal() -> dict:
    return {"value": "decimal", "required": False}


def _when(spec: dict, key: str, value: str | tuple[str, ...] | None = None) -> dict:
    """`spec`, read only when `key` is stated (`value` None), has `value`, or has one of the values
    of a tuple (`in`)."""
    if isinstance(value, tuple):
        return {**spec, "with": {"key": key, "in": list(value)}}
    return {**spec, "with": {"key": key, **({"value": value} if value is not None else {})}}


# The words of a stream, as the traffic driver of `wz-ap-demo` names them (`sessions_driver/stream.rs`,
# `PROCESSES` and `FILLS`), so a declared publisher and a driven one are written alike.
PROCESSES = ("periodic", "poisson", "burst")
FILLS = ("zero", "counter", "seeded")
# The words of a replay, as the driver's `replay` role names them (`roles/replay.rs`, `TIMINGS` and
# `MUTATIONS`; a mutation's parameters keep its names, `at_bit`, `keep`, `count`, `seed`).
TIMINGS = ("declared", "capture")
MUTATIONS = ("none", "flip_bit", "truncate", "extend", "scramble")


# The lifecycle verbs a commander may be granted, in the order the generator emits the image's lists
# of `Commanders` (`wz_session_core::lifecycle_wire::VERBS` names the same four), each with what the
# grant lets the commander have the node do (decision D12 of docs/session-lifecycle-intent.md).
COMMANDER_VERB_MEANS = {
    "open": "the node opens a session to the peer a zid names",
    "close": "the node closes a peer it holds, with its links, and drops it from its intent",
    "reset": "the node resets a peer it holds at a generation and keeps it in its intent",
    "status": "the node reports a peer's links, intent and machines; it changes nothing, but it "
              "reveals which peers the node holds, so it is granted like the others",
}
COMMANDER_VERBS = tuple(COMMANDER_VERB_MEANS)

# What a commander is held to beyond the shape of each key: each condition's `id`, what must `hold`,
# and the `refusal`, the text every finding of `validate` against it carries. A condition that names
# a key as `absent` refuses that key by its own refusal instead of the finding a key of another role
# gets. `validate` reads the refusals from here and `vocabulary` prints the table, so a consumer is
# told each condition in the words the validator refuses it with.
COMMANDER_CONDITIONS = (
    {"id": "secure_channel",
     "holds": "the node declares a `tls` router (`dial`), a `tls` peer or a `tls` listener: a "
              "commander is a zid a link's key proved, and only a secure channel proves one. The "
              "zid is the key of the link the query arrived on, one hop: a query that came through "
              "a router is the router's (the node proves the router's key, and nothing proves who "
              "asked the router), so a grant to a node's own zid is used only on a session that node "
              "holds with this one, which it opens to the `tls` listener or which this node opens to "
              "it as a `tls` peer. A grant to a router's zid is a grant to every node that router "
              "forwards a query from.",
     "refusal": "a commander is a zid a link's key proved, and only a secure channel proves one "
                "(decision D2 of docs/session-lifecycle-intent.md): declare a `tls` router, peer or "
                "listener, or no commander"},
    {"id": "one_pair",
     "holds": "a pair of a zid and a verb is declared once, across every commander of the node",
     "refusal": "a pair of a zid and a verb is declared once"},
    {"id": "no_locator", "absent": "locator",
     "holds": "a commander states no locator: it is a zid the node takes orders from, not a place "
              "it reaches or is reached at",
     "refusal": "a commander has no locator: it is a zid the node takes orders from, not a place it "
                "reaches"},
)


# The `verdict` words a reply to each lifecycle verb carries, as `wz_session_core::lifecycle_wire`
# writes them (each verdict's `WORDS`; a test there holds these lines to them).
VERDICT_WORDS_OF = {
    "close": ("closing", "already_closed", "not_found", "refused"),
    "reset": ("resetting", "already_closed", "not_found", "duplicate", "refused"),
    "status": ("status", "refused"),
    "open": ("opening", "refused"),
}

# What each `verdict` word says of the node that answered, and the member the line carries beside it.
VERDICT_MEANS = {
    "opening": "the node was asked to hold the peer; the dial is asynchronous, and a status reads "
               "how it ended",
    "closing": "the node ordered closed `links` links to the peer",
    "resetting": "the node ordered closed `links` links to the peer, and a machine that holds the "
                 "peer in the node's intent connects it again",
    "already_closed": "every session with the peer had already been ordered closed",
    "not_found": "the node holds no session with the peer",
    "duplicate": "a reset of this generation or a later one was already taken; `generation` is "
                 "the latest, and nothing was closed",
    "status": "the node's sessions with the peer, `open` and `closing` links, and whether a machine "
              "holds the peer in its `intent`",
    "refused": "the verb was not carried out, for the `reason` the line ends with",
}

# The sentences a refusal carries as its `reason`, a closed set, written as they stand.
REFUSAL_REASONS = (
    "this node does not permit closing the session with that peer",
    "the last chunk of the key is not a zid",
    "this node does not permit resetting the session with that peer",
    "the generation chunk of the key is not a number",
    "this node does not permit reading the status of the session with that peer",
    "this node does not permit opening a session with that peer",
    "the loop that would hold that peer is gone",
    "this node holds as many peers by their zid as it was built for",
    "this node cannot tell which node answers a dial, so it holds no peer by its zid",
)

# The line a querier whose key is a lifecycle verb's says for each reply it keeps, after its
# `HOST-WZ-REPLY` line: the members after `verdict=` are those its word carries, and `reason`, whose
# sentence has spaces, is last and runs to the end of the line. A reply that is no verdict document,
# or was cut before the members its word carries, is said as `unreadable`.
VERDICT_LINE = ("HOST-WZ-VERDICT <key> verdict=<word> [links=<n>] [generation=<n>] "
                "[open=<n> closing=<n> intent=<true|false>] [reason=<sentence>]")
VERDICT_UNREADABLE = "HOST-WZ-VERDICT <key> unreadable len=<n> kept=<n>"

# The channel a node takes lifecycle commands on beside its in-band verbs (`[node] control`, decision
# D7 of docs/session-lifecycle-intent.md), by the word that names it and what that word means. Absent,
# the node has none. A target builds a word when its image has the feature `control_features` names
# for it (`control_refusal`).
CONTROL_WORDS = {
    "pipe": "the node reads one command a line from its standard input and writes one answer a line "
            "to its standard output: the channel of the agent that started the process",
}
# The lines a `pipe` takes, as `wz_session_mcu::control_port` reads them (a test there holds these
# lines to its words); `<peer>` is a zid spelled as a key spells it.
CONTROL_COMMANDS = (
    "open <peer>",
    "open passive <peer>",
    "close <peer>",
    "reset <peer> <generation>",
    "status <peer>",
    "whoami",
)
# The words of `{"error":"<word>"}`, the answer to a line that is no command, a closed set as
# `wz_session_core::lifecycle_wire::ControlError` writes them (a test there holds these lines to it).
CONTROL_ERRORS = (
    "unknown-command",
    "open-takes-one-peer",
    "close-takes-one-peer",
    "reset-takes-a-peer-and-a-generation",
    "status-takes-one-peer",
    "whoami-takes-nothing",
    "line-too-long",
)
# The bytes of a command line the node reads, its end not counted (`LINE_BYTES` of
# crates/wz-runtime-posix/src/control.rs, which the self-test reads): a longer line is answered once,
# with `line-too-long`.
CONTROL_LINE_BYTES = 128
CONTROL_LINE_SOURCE = "crates/wz-runtime-posix/src/control.rs"
# What a `pipe` node writes where, the contract an agent reads its output by.
CONTROL_PIPE = {
    "stdin": "one command a line, ended by a line feed; white space around and between the words is "
             "ignored; a line of more than `line_bytes` bytes is no command",
    "stdout": "exactly one answer for each line read, in the order the lines came, each a JSON "
              "document on one line, and nothing else: the verdict a lifecycle verb answers with in "
              "band (`verdicts`), `{\"zid\":\"<zid>\"}` for `whoami`, `{\"error\":\"<word>\"}` for "
              "a line that is no command (`errors`). A last line with no line feed is not read",
    "stderr": "every other line the node says: the `HOST-WZ-` lines, the certificate it presents and "
              "its `wz:` diagnostics",
    "permits": "every verb a line asks: the authority of the channel is possession of the pipe "
               "(decision D12); the commanders a declaration names grant the verbs asked in band only",
    "repeat": "a command is safe to send again: `open` is idempotent, a repeated `close` is "
              "`already_closed`, a repeated `reset` carries its generation",
    "end": "the end of standard input (or none at all, `/dev/null`) closes the channel and nothing "
           "else: the lines that came whole before it are answered, the node runs on with its "
           "session and its verbs asked in band, reads no line again and writes nothing more on "
           "standard output; it stops on a signal",
}


# What a querier of a lifecycle verb states instead of a key (`querier` in ENTITY_SHAPES): the verb,
# the node asked (`of`, the zid of one of the node's `peer` endpoints), the node the verb is about
# (`about`, a zid or `self`), the role the asked node answers its verbs under (`whatami`; a declared
# node's verbs answer as `client`), a reset's `generation` and an open's `mode`. The generator makes
# the key from them, `@/<of>/<whatami>/session/<verb>/[<generation>/|passive/]<about>`, as
# `wz_session_core::lifecycle_wire::VerbKey` reads it; `about = "self"` is the node's own zid, which
# the node knows only when it runs (a key it makes at start, or the one its `[identity]` names), so
# the node puts it at the end of the key then.
VERBS_ASKED = tuple(VERDICT_WORDS_OF)
WHATAMI_ASKED = ("client", "peer", "router")
OPEN_MODES = ("dial", "passive")
ABOUT_SELF = "self"
# What the vocabulary says of the key of such a querier, so a consumer joins a line to the querier
# that asked without spelling the key itself.
VERB_QUERIER_KEY = ("a querier stated with `verb` asks the key the generator makes from its words, "
                    "`@/<of>/<whatami>/session/<verb>/<about>`, with `<generation>/` before `<about>` "
                    "for `reset` and `passive/` for an `open` whose `mode` is `passive`; `about = "
                    "\"self\"` is the node's own zid, which it puts there when it runs. When it "
                    "starts, the node says each querier's key once, `HOST-WZ-QUERIER <n> <key>`, "
                    "`<n>` the querier's place among the declaration's queriers from 0; its "
                    "HOST-WZ-ASKED, HOST-WZ-REPLY and HOST-WZ-VERDICT lines carry that key, so a "
                    "line is joined to the querier that asked by the key its HOST-WZ-QUERIER line "
                    "names")
# The widest zid, for the longest key a querier about `self` can ask.
WIDEST_ZID = "f" * 32


def verb_key(ent: dict, about: str) -> str:
    """The key a querier of a lifecycle verb asks (valid input), about `about`: its own `about`, or
    the empty text for the prefix a node about `self` puts its zid after."""
    verb = ent["verb"]
    argument = (f"{ent['generation']}/" if verb == "reset"
                else "passive/" if verb == "open" and ent.get("mode", "dial") == "passive" else "")
    return f"@/{ent['of']}/{ent.get('whatami', 'client')}/session/{verb}/{argument}{about}"


def entity_key(ent: dict) -> object:
    """The key an entity is on, as the checks and the cells name it: the one it states, or the one
    the generator makes for a querier of a verb, with `self` spelled as the word, or `None` for a
    querier of a verb whose words make no key (any input)."""
    if ent.get("kind") == "querier" and "verb" in ent and "key" not in ent:
        verb, generation = ent.get("verb"), ent.get("generation")
        words = (verb in VERBS_ASKED and isinstance(ent.get("of"), str) and isinstance(ent.get("about"), str)
                 and (verb != "reset" or (isinstance(generation, int) and not isinstance(generation, bool))))
        return verb_key(ent, ent["about"]) if words else None
    return ent.get("key")


def verb_querier_problems(who: str, ent: dict, data: dict) -> list[str]:
    """Why a querier of a verb names no node it can ask (any input): `of` must be the zid of one of
    the node's `peer` endpoints, since a verb is asked of a node the node holds, and `about` a zid or
    `self`. The words and the integers are `value_problems`'."""
    out = []
    of, about = ent.get("of"), ent.get("about")
    if not isinstance(of, str) or ZID_RE.fullmatch(of) is None:
        out.append(f"{who}: of is {of!r}, not a zid")
    elif of not in peer_zids_of(data):
        out.append(f"{who}: of is {of!r}, which no `peer` endpoint of this node names: a verb is "
                   "asked of a node the node holds by its zid")
    if not isinstance(about, str) or (about != ABOUT_SELF and ZID_RE.fullmatch(about) is None):
        out.append(f"{who}: about is {about!r}, neither a zid nor `{ABOUT_SELF}`")
    elif about == ABOUT_SELF and states_closed_key_set(data):
        out.append(f"{who}: a querier about `{ABOUT_SELF}` asks a key the node ends with its zid when "
                   "it runs, and a closed key set lists the keys when the node is built: name the "
                   "zid, or leave the key set open")
    return out


# The roles whose `tls/` locator is a secure channel the node holds: a router it dials, a peer it
# holds by its zid and the port it listens on. A group is UDP, and a commander is no place at all.
SECURE_ROLES = ("dial", "peer", "listen")


def is_secure(ep: object) -> bool:
    """Whether the endpoint `ep` is a secure channel the node holds (any input)."""
    return (isinstance(ep, dict) and ep.get("role") in SECURE_ROLES
            and isinstance(ep.get("locator"), str) and ep["locator"].startswith("tls/"))


def condition_refusal(conditions: tuple[dict, ...], name: str) -> str:
    """The refusal of the condition `name` of a role's table."""
    return next(c["refusal"] for c in conditions if c["id"] == name)


# The widths of the sequence numbers a link may offer, as the `sn-resolution` policy names them.
SN_RESOLUTIONS = ("bits-8", "bits-16", "bits-32", "bits-64")
# The width one link offers: `session`, the default, is the session's `sn-resolution`.
LINK_SN_RESOLUTION = _word(("session",) + SN_RESOLUTIONS, "session")

ENDPOINT_SHAPES = {
    "dial":{"keys": {"locator": _key("locator"), "sn_resolution": LINK_SN_RESOLUTION}},
    "listen": {"keys": {"locator": _key("locator"), "accepts": _int(1, "max_accepts"),
                        "sn_resolution": LINK_SN_RESOLUTION}},
    "multicast": {"keys": {"locator": _key("locator"), "members": _int(1, "max_members"),
                           # Upstream's `ttl` endpoint key of a UDP group: set only when stated, as
                           # zenoh sets it, so a group that states none sends with the kernel's.
                           "ttl": _int(1, 255, required=False),
                           "sn_resolution": LINK_SN_RESOLUTION,
                           # The keepalives the group sends in one lease: left out, the session's.
                           "keep_alive": _int(1, 4294967295, required=False)}},
    "peer": {"keys": {"locator": _key("locator"), "zid": _key("zid")}},
    # Not an endpoint a node reaches or is reached at: the zid of a node it takes orders from, so it
    # has no locator.
    "commander": {"keys": {"zid": _key("zid"), "verbs": _words(COMMANDER_VERB_MEANS)},
                  "conditions": COMMANDER_CONDITIONS},
}
# `count` is how many of a kind one node holds: a target's field, or the budget (`limit`) a declaration
# may raise.
ENTITY_SHAPES = {
    "publisher": {"is": "puts a stream of its own", "count": {"max": "max_publishers"},
                  "keys": {"key": _key("key"), "period_ms": _int(1, "period_max", required=False),
                           "rate_per_s": _rate("gap_min_ns", "gap_max_ns"),
                           "arrivals": _word(PROCESSES, "periodic"),
                           "arrival_seed": _when(_int(0, "seed_max"), "arrivals", "poisson"),
                           "burst": _when(_int(1, "burst_max"), "arrivals", "burst"),
                           "document_bytes": _int(0, "publish_max", required=False),
                           "payload_bytes": _int(1, "publish_max", required=False),
                           "fill": _when(_word(FILLS, "counter"), "payload_bytes"),
                           "seed": _when(_int(0, "seed_max"), "fill", "seeded")},
                  "one_of": [["period_ms", "rate_per_s"], ["document_bytes", "payload_bytes"]]},
    "subscriber": {"is": "keeps what it receives", "count": {"limit": "MAX_SUBSCRIPTIONS"},
                   "keys": {"key": _key("key-expression"), "sample_bytes": _int(1, "sample_max")}},
    "queryable": {"is": "answers from a document or from what a subscriber or querier keeps",
                  "count": {"limit": "MAX_QUERYABLES"},
                  "keys": {"key": _key("key-expression"), "document_bytes": _int(0, "document_max", required=False),
                           "from": _key("cell-key", required=False)},
                  "one_of": [["document_bytes", "from"]]},
    # A querier asks a key it states, or a lifecycle verb of a node it holds as a `peer` endpoint,
    # whose key the generator makes (`verb_key`), so a declaration never spells the key's grammar.
    "querier": {"is": "asks and keeps what comes back", "count": {"max": "max_queriers"},
                "keys": {"key": _key("key-expression", required=False),
                         "verb": {"value": "word", "required": False, "choices": list(VERBS_ASKED)},
                         "of": _when(_key("peer-zid"), "verb"),
                         "about": _when(_key("about"), "verb"),
                         "whatami": _when(_word(WHATAMI_ASKED, "client"), "verb"),
                         # A TOML integer is signed 64-bit, so a declaration states up to its
                         # largest; a node takes generations up to 2^64 - 1 on the wire.
                         "generation": _when(_int(0, 2**63 - 1), "verb", "reset"),
                         "mode": _when(_word(OPEN_MODES, "dial"), "verb", "open"),
                         "period_ms": _int(1, "period_max"),
                         "timeout_ms": _int(1, "timeout_max"), "reply_bytes": _int(1, "sample_max")},
                "one_of": [["key", "verb"]]},
    "liveliness-token": {"is": "is only its key", "count": {"max": "max_tokens"}, "keys": {"key": _key("key")}},
    "replay": {"is": "puts a recorded sequence of samples on each session", "count": {"max": "max_replays"},
               "keys": {"key": _key("key"), "timing": _word(TIMINGS, "declared"),
                        "gap_ms": _int(0, "period_max", required=False, default=100),
                        "speed": _decimal(),
                        "max_gap_ms": _int(0, "period_max", required=False, default=10_000)}},
}

# A replay's samples are tables of their own (`[[sample]]`), since a declaration's tables do not
# nest: each names the replay it belongs to by that replay's key (as a queryable's `from` names a
# cell), and is put on its own `key` or, when it states none, on the replay's.
SAMPLE_SHAPE = {
    "keys": {"replay": _key("replay-key"), "key": _key("key", required=False),
             "text": _key("text", required=False), "hex": _key("hex", required=False),
             "captured_at_ms": _int(0, "seed_max", required=False),
             "mutation": _word(MUTATIONS, "none"),
             "at_bit": _when(_int(0, "bit_max"), "mutation", "flip_bit"),
             "keep": _when(_int(0, "publish_max"), "mutation", "truncate"),
             "count": _when(_int(0, "publish_max"), "mutation", "extend"),
             "seed": _when(_int(0, "seed_max"), "mutation", ("extend", "scramble"))},
    "one_of": [["text", "hex"]],
}
SAMPLE_KEYS = set(SAMPLE_SHAPE["keys"])

# The words a declaration may use. A word outside these is a typo; one inside them that a target does
# not build is a refusal with the target's own reason.
ENDPOINT_ROLES = tuple(ENDPOINT_SHAPES)
ENTITY_KINDS = tuple(ENTITY_SHAPES)
NODE_KEYS = {"id", "help", "target", "control"}
ENDPOINT_KEYS = {"role"} | {k for shape in ENDPOINT_SHAPES.values() for k in shape["keys"]}
ENTITY_KEYS = {"kind"} | {k for shape in ENTITY_SHAPES.values() for k in shape["keys"]}
TOP_KEYS = {"schema", "node", "endpoint", "entity", "sample", "limits", "policy", "allow", "identity"}

# A node's identity, provisioned to the device apart from the program (`[identity]`): the files of
# its certificate and of the certificate's private key, read when the node starts. The key of a
# secure channel is the node's zid (decision D1), so a node that names its files has a zid known
# before it runs, which another node's grant can name (`--zid-of`); a node that names none makes a
# key when it starts, and its zid is known only once it has. Files and not the image's bytes: the
# key is the device's secret, and an image is a file that is packaged, hashed and handed around.
IDENTITY_KEYS = {
    "certificate": "the file of the node's certificate and then its intermediates, PEM: an absolute "
                   "path on the device",
    "private_key": "the file of the certificate's private key, PEM, which the node reads only when "
                   "its owner alone may read it: an absolute path on the device",
}
# What the zid of an identity is, in the words the vocabulary states it in, and the tool that
# computes it (so a consumer does not write the rule again).
IDENTITY_ZID = ("the first 16 bytes of SHA-256 over the certificate's SubjectPublicKeyInfo (DER), "
                "spelled as zenoh spells a zid: lowercase hex of those bytes read as a little-endian "
                "integer")
IDENTITY_ZID_TOOL = "python3 scripts/lib/wz_node.py --zid-of <certificate or public key, PEM>"
# How the files are made: on the device, by the node's own executable, so that the key is made by
# the library that presents it (a P-256 key, which the node's TF-PSA-Crypto takes) and never leaves
# the device; the lab is handed the certificate alone and computes the zid from it.
IDENTITY_MAKE = "<the node's executable> --make-identity <certificate> <private_key>"
IDENTITY_MAKES = ("run on the device the node runs on, with the two paths its `[identity]` names: "
                  "makes a P-256 key and a certificate self-signed over it, writes the key readable "
                  "by its owner alone (0600) and the certificate beside it, and prints the "
                  "certificate (PEM) on standard output, the one thing the lab takes away. When both "
                  "files are there already it makes nothing and prints the certificate they hold, so "
                  "registering a device again does not change its zid; when only one is there it "
                  "makes nothing and fails, naming the other; nothing is ever overwritten. Every "
                  "executable of a node with a secure channel carries the command, whatever its "
                  "declaration")
IDENTITY_REFUSED_INSECURE = ("identity: a node's identity is the key its secure channel presents, "
                             "and the node declares no `tls` router, peer or listener")


def identity_problems(data: dict) -> list[str]:
    """Why the node's `[identity]` is not one it can take (any input; none when it states none)."""
    ident = data.get("identity")
    if ident is None:
        return []
    if not isinstance(ident, dict):
        return ["identity: [identity] is a table of certificate and private_key"]
    out = [f"identity: `{extra}` is not a key of [identity]" for extra in sorted(set(ident) - set(IDENTITY_KEYS))]
    for key in IDENTITY_KEYS:
        value = ident.get(key)
        if not isinstance(value, str) or not value.startswith("/") or any(c in value for c in "\0\n\"\\"):
            out.append(f"identity: {key} is {value!r}, not an absolute path on the device")
    if not any(is_secure(ep) for ep in data.get("endpoint", []) if isinstance(data.get("endpoint"), list)):
        out.append(IDENTITY_REFUSED_INSECURE)
    return out


def der_element(der: bytes, at: int) -> tuple[int, int, int]:
    """The DER element at `at`: its tag, where its contents start and where they end."""
    tag, length, at = der[at], der[at + 1], at + 2
    if length & 0x80:
        count = length & 0x7F
        length, at = int.from_bytes(der[at:at + count], "big"), at + count
    if at + length > len(der):
        raise ValueError("the DER runs past its end")
    return tag, at, at + length


def spki_of(pem: str) -> bytes:
    """The DER `SubjectPublicKeyInfo` of a PEM certificate (its own, the first of a chain) or a PEM
    public key."""
    match = re.search(r"-----BEGIN (CERTIFICATE|PUBLIC KEY)-----(.*?)-----END \1-----", pem, re.S)
    if match is None:
        raise ValueError("no PEM certificate or public key in it")
    der = base64.b64decode("".join(match[2].split()))
    if match[1] == "PUBLIC KEY":
        return der
    _, tbs_at, _ = der_element(der, 0)  # Certificate
    _, at, _ = der_element(der, tbs_at)  # TBSCertificate
    tag, _, end = der_element(der, at)
    if tag == 0xA0:  # [0] version
        at = end
    for _ in range(5):  # serialNumber, signature, issuer, validity, subject
        at = der_element(der, at)[2]
    tag, _, end = der_element(der, at)
    if tag != 0x30:
        raise ValueError("the certificate's subjectPublicKeyInfo is not where X.509 puts it")
    return der[at:end]


def zid_of(pem: str) -> str:
    """The zid the key of a PEM certificate or public key names (`IDENTITY_ZID`), as zenoh spells
    it: what `wz_session_core::credential_identity::zid_from_spki_der` computes, and what the node
    prints once it holds the key."""
    digest = hashlib.sha256(spki_of(pem)).digest()[:16]
    return format(int.from_bytes(digest, "little"), "x")


def bound(target: dict, value: int | str) -> int:
    """A bound of the shape table: a number, or the target's field that holds it."""
    return target[value] if isinstance(value, str) else value


def owners(shapes: dict, key: str) -> list[str]:
    """The words whose shape has `key`, in the table's order."""
    return [word for word, shape in shapes.items() if key in shape["keys"]]


DECIMAL_RE = re.compile(r"([0-9]+)(?:\.([0-9]+))?")


def decimal_parts(text: object) -> tuple[tuple[int, int] | None, str | None]:
    """The (mantissa, scale) of a positive decimal written as `text`, or why it is not one:
    `wz_workload::arrivals::Decimal::parse` (digits, and a point and digits if any; at most 18
    significant digits; greater than zero)."""
    match = DECIMAL_RE.fullmatch(text) if isinstance(text, str) else None
    if match is None:
        return None, "not a positive decimal written as a string: digits, and a point and digits if any"
    whole, fraction = match[1], (match[2] or "").rstrip("0")
    if len(whole.lstrip("0")) + len(fraction) > 18:
        return None, "has more than 18 significant digits"
    mantissa = int(whole + fraction)
    if mantissa == 0:
        return None, "must be greater than zero"
    return (mantissa, len(fraction)), None


def rate_gap_ns(text: object) -> tuple[int | None, str | None]:
    """The gap between two puts of a rate written as `text`, in nanoseconds rounded down, or why
    `text` is not a rate: `wz_workload::arrivals::Decimal::parse` and `gap_nanos` (exactly
    10^9 x 10^scale / mantissa), so a declared rate and a driven one give one gap to the nanosecond."""
    parts, why = decimal_parts(text)
    if parts is None:
        return None, why
    mantissa, scale = parts
    return 10**9 * 10**scale // mantissa, None


HEX_RE = re.compile(r"(?:[0-9a-fA-F]{2})*")


def holds(item: dict, keys: dict, condition: dict) -> bool:
    """Whether the `with` condition of a key holds for `item`: the key it names is stated, or has
    the value it names, or one of the values it lists (a word's default counting as stated)."""
    if "value" not in condition and "in" not in condition:
        return condition["key"] in item
    value = item.get(condition["key"], keys[condition["key"]].get("default"))
    return value in condition["in"] if "in" in condition else value == condition["value"]


def value_problems(who: str, item: dict, keys: dict, target: dict) -> list[str]:
    """Each integer, word, words, rate, decimal, text or hex key of a word's shape that is missing (when
    required) or outside its bounds, and each key stated where its `with` condition does not hold."""
    out = []
    for key, spec in keys.items():
        condition = spec.get("with")
        if condition is not None and not holds(item, keys, condition):
            if key in item:
                if "in" in condition:
                    when = f"`{condition['key']}` is one of {', '.join(map(repr, condition['in']))}"
                elif "value" in condition:
                    when = f"`{condition['key']}` is {condition['value']!r}"
                else:
                    when = f"`{condition['key']}` is stated"
                out.append(f"{who}: `{key}` is read only when {when}")
            continue
        kinds = ("integer", "word", "words", "rate", "decimal", "text", "hex")
        if spec["value"] not in kinds or (key not in item and not spec["required"]):
            continue
        value = item.get(key)
        if spec["value"] == "integer":
            low, high = bound(target, spec["min"]), bound(target, spec["max"])
            if isinstance(value, bool) or not isinstance(value, int) or not low <= value <= high:
                out.append(f"{who}: {key} is {value!r}, not an integer from {low} to {high}")
        elif spec["value"] == "word":
            if value not in spec["choices"]:
                out.append(f"{who}: {key} is {value!r}, not one of {', '.join(spec['choices'])}")
        elif spec["value"] == "words":
            named = [w.strip() for w in value.split(",")] if isinstance(value, str) else []
            if not named or any(w not in spec["choices"] for w in named):
                out.append(f"{who}: {key} is {value!r}, not a comma-separated list of "
                           f"{', '.join(spec['choices'])}")
        elif spec["value"] == "decimal":
            _, why = decimal_parts(value)
            if why is not None:
                out.append(f"{who}: {key} is {value!r}, {why}")
        elif spec["value"] == "text":
            if not isinstance(value, str):
                out.append(f"{who}: {key} is {value!r}, not a string")
        elif spec["value"] == "hex":
            if not isinstance(value, str) or HEX_RE.fullmatch(value) is None:
                out.append(f"{who}: {key} is {value!r}, not hex: two digits a byte")
        else:
            gap, why = rate_gap_ns(value)
            low, high = bound(target, spec["min_gap_ns"]), bound(target, spec["max_gap_ns"])
            if why is not None:
                out.append(f"{who}: {key} is {value!r}, {why}")
            elif not low <= gap <= high:
                out.append(f"{who}: {key} is {value!r}, a gap of {gap} ns between two puts, not from "
                           f"{low} to {high} ns")
    return out

# What each target builds. `slot` is the per-session fixed-memory profile of the cooperative runtime:
# one dialled session, no allocator, queries answered from documents that are prefixes of one static.
TARGETS = {
    "slot": {
        # The package the node is built in, whose cargo config states the budgets it holds.
        "image": "deploy/host-slot-node",
        # The endpoints of each role a node holds: the one router it dials (the connect manager's
        # row, `MAX_STATIC_CONNECT`), the one port it listens on and the peers it holds by their zid
        # (each a connection machine of some 930 bytes and two rows of the locator directory,
        # `MAX_PEER_NODES`, which a declaration's peers set when it states none). The sessions of the node are
        # the dialled one and `accepts` more, which is the size of its session table.
        "endpoint_limits": {"dial": 1, "listen": 1, "multicast": 1, "peer": 4, "commander": 8},
        # The keys of an endpoint the node's own image does not build, with why; the C session of
        # the node carries each (`c_session`), so only the image refuses them.
        "image_refused_endpoint_keys": {
            "sn_resolution": "the image's sessions offer the width of its `sn-resolution` policy on "
                             "every link",
            "keep_alive": "the image's group keeps zenoh's timing, one for every group",
        },
        "schemes": ("tcp", "udp", "tls"),
        # What the node asks of the device whatever it declares (docs/target-build-contract.md T9):
        # the posix runtime under it is one thread that keeps a monotonic clock, and the node draws
        # its signing key from `getrandom` at start and stops when it cannot (`NO_ENTROPY`). It
        # starts no thread, reads no calendar time (its TLS certificate's validity is a fixed span,
        # `wz_tls.c`) and reads no file, so the host build's `[os] base` is not this node's.
        "os_always": ("entropy",),
        # What a group may ask for besides its socket: the interfaces are listed only when routing
        # has no interface for the group (`multicast_interface` of wz-runtime-posix).
        "group_may": ("interface-list",),
        # What the secure channel may ask for besides its socket: its random generator reseeds a
        # process that finds itself a forked child with the time of day mixed into the seed (the
        # fork protection of `core/psa_crypto_random.c` in the pinned TF-PSA-Crypto, on a Unix-like
        # platform when the build leaves mbedTLS's time option, MBEDTLS_HAVE_TIME, undefined), so
        # the file imports `gettimeofday`. The node
        # never forks, so a run does not ask; a device must still provide it.
        "tls_may": ("wall-clock",),
        # A group is UDP: a member's datagrams are the group's, with no connection to hold.
        "multicast_schemes": ("udp",),
        # The members of the group the node tracks at once, each a row of its peer table.
        "max_members": 8,
        # What a group carries with no allocator: the literal Put is the whole of its outbound
        # vocabulary, so a node that has a group publishes and subscribes. A kind the group cannot
        # carry is refused for the node as a whole, since every entity is carried by every plane the
        # node has, and one the group silently dropped would be a node that lost it.
        "group_kinds": {"publisher", "subscriber"},
        "group_refused": {
            "queryable": "the reply a queryable writes (Response and ResponseFinal) has no form "
            "without an allocator in the group's emit yet",
            "querier": "the Request a querier asks with has no form without an allocator in the "
            "group's emit yet",
            "liveliness-token": "the answer a token gives to an interest (DeclareReply) has no form "
            "without an allocator in the group's emit yet",
            "replay": "a replay's sample is mutated into the node's one buffer, which a put on the "
            "group cannot borrow for as long as the group's pump holds it",
        },
        # A key of a kind the group carries that the group cannot carry, by kind and key.
        "group_refused_keys": {
            "publisher": {
                "payload_bytes": "a put on the group borrows its bytes for as long as the group's "
                "pump holds it, which a body made for each put in the node's one buffer cannot "
                "give; a group's publisher puts a document",
            },
        },
        # A listener is a stream's: a `tcp/` connection is a link the moment it is accepted, and a
        # `tls/` one once its handshake has proved the zid of the node that opened it (the secure
        # channel's server side, mutual authentication as a dial has it).
        "listen_schemes": ("tcp", "tls"),
        # The feature of the image a role needs beyond its endpoint: a role is built only where the
        # image's own Cargo.toml has it (`role_refusal`), so the vocabulary says a target builds a
        # role exactly when its image does what the role grants. A commander's grant is decided by
        # the verbs the image binds in band.
        "role_features": {"commander": "verbs"},
        # The feature of the image each word of `[node] control` needs, the same way: the channel
        # on standard input and output is `src/control.rs`.
        "control_features": {"pipe": "control"},
        # A peer held by its zid is dialled over a secure channel: only that proves the node that
        # answered is the one the zid names (decision D4 of docs/session-lifecycle-intent.md).
        "peer_schemes": ("tls",),
        # The sessions a peer opened that the node holds at once; each is a session slot, a pump
        # cell and a task cell of the node's tables, and a pair of link buffers.
        "max_accepts": 4,
        "entity_kinds": {"queryable", "subscriber", "publisher", "querier", "liveliness-token", "replay"},
        # `DOC_MAX` of the same file: the static every document is a prefix of.
        "document_max": 4096,
        # The bytes of a payload a subscription keeps (`LatestCells` of `wz_session_mcu::latest`).
        "sample_max": 4096,
        # What a publisher puts: one document or a body made for each put (in the node's one
        # `MadeBuffer`, sized by the longest), at most what a frame carries with room to spare, and
        # the schedules of at most `max_publishers` in the session's task cell.
        "publish_max": 1024,
        "max_publishers": 4,
        # A replay's samples are read-only data of the image and its state is in the session's task
        # cell beside the publishers'; a sample is put as written or mutated into the same buffer, so
        # it and its mutated form are held to `publish_max`, and a flipped bit to the bits of that.
        "max_replays": 2,
        "max_samples": 64,
        "bit_max": 1024 * 8 - 1,
        # The gaps of a publisher's arrivals: its clock is the millisecond, so a gap shorter than one
        # would be puts the node makes in the same tick (a rate of at most 1000 a second), and the
        # longest is `period_max`'s. A Poisson process draws gaps shorter than its mean; those are made
        # at once and how late they were is counted, never thinned (`wz_session_mcu::slot_publisher`).
        "gap_min_ns": 1_000_000,
        "gap_max_ns": 3_600_000 * 1_000_000,
        # A burst is made at most `CATCH_UP` puts a round (`slot_publisher`), the rest in rounds the
        # node wakes for at once; the bound is a batch a frame-sized put of each fits a link with.
        "burst_max": 1024,
        # A seed is a TOML integer, which is signed 64-bit; the generators take its bits.
        "seed_max": 2**63 - 1,
        # A querier keeps its latest reply in a cell, so it is held to the cell's size (`sample_max`),
        # and its schedule is in the same task cell.
        "max_queriers": 4,
        "timeout_max": 60_000,
        "period_max": 3_600_000,
        # A token is only a declaration, so the bound is what the declarations of a session establishing
        # can carry: a node of four tokens and a document is what the witness runs, and every one of
        # the five is seen by the router (`wz_declared_token_zenohd_interop.rs`).
        "max_tokens": 4,
        "refused": {},
        # Why a listener over this scheme is not built, by scheme.
        "listen_refused": {
            "udp": "a datagram listener answers the sender of an InitSyn and the slot node's "
            "accept loop is a stream's",
        },
    },
}

# A locator's address is an IPv4 one or a bracketed IPv6 one, as zenoh writes a socket address
# (`io/zenoh-link-commons/src/lib.rs` @ `pub async fn get_ip_addrs(`) and the node's own reader
# takes it (`crates/wz-runtime-coop/src/locator_text.rs`, `parse_endpoint`). The IPv6 text is
# held to an address by `ipaddress`, not by the pattern.
LOCATOR_RE = re.compile(
    r"(?P<scheme>[a-z]+)/"
    r"(?:(?P<a>\d{1,3})\.(?P<b>\d{1,3})\.(?P<c>\d{1,3})\.(?P<d>\d{1,3})|\[(?P<v6>[0-9A-Fa-f:.]+)\])"
    r":(?P<port>\d{1,5})")


def locator_ip(match: re.Match) -> ipaddress.IPv4Address | ipaddress.IPv6Address | None:
    """The address a matched locator names, or None for an IPv4 octet above 255 or with a leading
    zero (which the node's reader refuses, as `core::net` does) or an IPv6 text that is no
    address."""
    try:
        if match["v6"] is not None:
            return ipaddress.IPv6Address(match["v6"])
        return ipaddress.IPv4Address(".".join(match[o] for o in "abcd"))
    except ValueError:
        return None


def rust_ip(match: re.Match | None) -> str:
    """The `core::net::IpAddr` constant expression of a matched locator's address, the
    unspecified IPv4 address when there is none: `Ipv4Addr::new(a, b, c, d)` for IPv4,
    `Ipv6Addr::from_bits` of the 128-bit value for IPv6, which is one fixed width whatever the
    address and so one line that rustfmt leaves as it is."""
    ip = locator_ip(match) if match else ipaddress.IPv4Address(0)
    if isinstance(ip, ipaddress.IPv6Address):
        return f"core::net::IpAddr::V6(core::net::Ipv6Addr::from_bits(0x{int(ip):032x}))"
    a, b, c, d = ip.packed
    return f"core::net::IpAddr::V4(core::net::Ipv4Addr::new({a}, {b}, {c}, {d}))"


def image_limits(target: dict) -> dict[str, int]:
    """The budgets the target's image states in its own cargo config (`[env]` of
    `<image>/.cargo/config.toml`, `WZ_LIMIT_<NAME>`): what a node of that target holds when its
    declaration says nothing, because the build runs in the image's directory and cargo applies the
    file there. Read from the file and not copied, so the generator and the build cannot disagree
    about the size of a table."""
    text = (ROOT / target["image"] / ".cargo" / "config.toml").read_text(encoding="utf-8")
    env = wz_config.read_decl_toml(text).get("env", {})
    return {
        name.removeprefix("WZ_LIMIT_"): int(value)
        for name, value in env.items()
        if name.startswith("WZ_LIMIT_")
    }


def image_features(target: dict) -> set[str]:
    """The cargo features the target's image declares (`[features]` of `<image>/Cargo.toml`, as
    cargo reads it), so a role cannot be called built for a feature the image does not have."""
    return set(wz_config.package_features(ROOT / target["image"] / "Cargo.toml"))


def role_refusal(target: dict, role: str) -> str | None:
    """Why `target` does not build the endpoint `role`, or None when it does: the target's own
    refusal, or the feature of its image the role needs (`role_features`) that the image does not
    have."""
    if role not in target["endpoint_limits"]:
        return target["refused"][role]
    feature = target.get("role_features", {}).get(role)
    if feature is not None and feature not in image_features(target):
        return (f"the image {target['image']} has no `{feature}` feature, which is what does what a "
                f"`{role}` grants")
    return None


def control_refusal(target: dict, word: str) -> str | None:
    """Why `target` does not build the control channel `word` (a word of `CONTROL_WORDS`), or None
    when it does: the target names no feature for it, or its image does not have that feature."""
    feature = target.get("control_features", {}).get(word)
    if feature is None:
        return f"the target has no `{word}` channel"
    if feature not in image_features(target):
        return (f"the image {target['image']} has no `{feature}` feature, which is what does what a "
                f"`{word}` channel takes")
    return None


def limit_values(decl: dict, stated: dict, image: dict[str, int]) -> tuple[dict[str, int], list[str]]:
    """The effective value of every declared limit: the node's, else the image's, else the
    declaration's default."""
    known = {lim["id"]: lim["default"] for lim in decl["limits"]}
    known.update({k: v for k, v in image.items() if k in known})
    problems = []
    for name, value in stated.items():
        if name not in known:
            problems.append(f"limits: `{name}` is not a limit deploy/wz-config.toml declares")
        elif isinstance(value, bool) or not isinstance(value, int) or value < 1:
            problems.append(f"limits: `{name}` is {value!r}, not a positive integer")
    return ({**known, **{k: v for k, v in stated.items() if k in known and isinstance(v, int)}}, problems)


def policy_problems(decl: dict, stated: dict) -> list[str]:
    """Why a node's `[policy]` table is not a build a policy catalogue can give: a policy the
    declaration does not have, a value that is not one the policy takes (`on` or `off` for a bool,
    one of its choices otherwise)."""
    known = {pol["id"]: pol for pol in decl["policies"]}
    problems = []
    for name, value in stated.items():
        pol = known.get(name)
        if pol is None:
            problems.append(f"policy: `{name}` is not a policy deploy/wz-config.toml declares")
            continue
        allowed = ["on", "off"] if pol["kind"] == "bool" else list(pol["choices"])
        if not isinstance(value, str) or value not in allowed:
            problems.append(f"policy: `{name}` is {value!r}, one of {', '.join(allowed)}")
    return problems


def validate(name: str, data: dict, decl: dict, image: bool = True) -> list[str]:
    """Every reason `data` (the file `name`, read) is not a node its target can build: as the
    target's own image when `image`, else as the C session of the node (`c_session`), which
    carries the keys the image refuses (`image_refused_endpoint_keys`)."""
    out = []
    for extra in sorted(set(data) - TOP_KEYS):
        out.append(f"`{extra}` is not a table a node declaration has")
    if data.get("schema") != DECLARATION_SCHEMA:
        return out + [f"schema is {data.get('schema')!r}; this reader reads node declarations of schema "
                      f"{DECLARATION_SCHEMA} (state `schema = {DECLARATION_SCHEMA}` at the top)"]
    node = data.get("node")
    if not isinstance(node, dict):
        return out + ["there is no [node] table"]
    for extra in sorted(set(node) - NODE_KEYS):
        out.append(f"node: `{extra}` is not a key of [node]")
    if node.get("id") != name:
        out.append(f"node: id is {node.get('id')!r}, the file is named {name!r}")
    if not isinstance(node.get("help"), str) or not node["help"].strip():
        out.append("node: help is missing")
    target = TARGETS.get(node.get("target"))
    if target is None:
        return out + [f"node: target is {node.get('target')!r}, not one of {', '.join(sorted(TARGETS))}"]
    if "control" in node:
        control = node["control"]
        if control not in CONTROL_WORDS:
            out.append(f"node: control is {control!r}, not one of {', '.join(CONTROL_WORDS)}")
        elif (why_not := control_refusal(target, control)) is not None:
            out.append(f"node: a `{control}` control channel is not built on {node['target']}: {why_not}")

    values, problems = limit_values(decl, data.get("limits", {}), image_limits(target))
    out += problems
    stated_policy = data.get("policy", {})
    if not isinstance(stated_policy, dict):
        out.append("policy: [policy] is a table of <policy-id> = \"<value>\"")
    else:
        out += policy_problems(decl, stated_policy)

    endpoints = data.get("endpoint", [])
    # A commander is not a place the node reaches or is reached at, so a node of commanders alone has
    # no endpoint.
    if not [ep for ep in endpoints if isinstance(ep, dict) and ep.get("role") != "commander"]:
        out.append("a node with no endpoint neither reaches anything nor is reached: declare one [[endpoint]]")
    held: dict[str, int] = {}
    peer_zids: set[str] = set()
    commanded: set[tuple[str, str]] = set()
    for n, ep in enumerate(endpoints, 1):
        who = f"endpoint {n}"
        for extra in sorted(set(ep) - ENDPOINT_KEYS):
            out.append(f"{who}: `{extra}` is not a key of [[endpoint]]")
        role = ep.get("role")
        if role not in ENDPOINT_ROLES:
            out.append(f"{who}: role is {role!r}, not one of {', '.join(ENDPOINT_ROLES)}")
        elif (why_not := role_refusal(target, role)) is not None:
            out.append(f"{who}: a `{role}` endpoint is not built on {node['target']}: {why_not}")
        else:
            held[role] = held.get(role, 0) + 1
            if held[role] == target["endpoint_limits"][role] + 1:
                out.append(f"{who}: more than {target['endpoint_limits'][role]} `{role}` endpoint(s); the "
                           f"{node['target']} target holds {target['endpoint_limits'][role]}")
        if role in ENDPOINT_SHAPES:
            keys = ENDPOINT_SHAPES[role]["keys"]
            absent = {c["absent"]: c["refusal"] for c in ENDPOINT_SHAPES[role].get("conditions", ())
                      if "absent" in c}
            for extra in sorted(set(absent) & set(ep)):
                out.append(f"{who}: {absent[extra]}")
            for extra in sorted((set(ep) & ENDPOINT_KEYS) - set(keys) - {"role"} - set(absent)):
                out.append(f"{who}: only a {' or a '.join(f'`{r}`' for r in owners(ENDPOINT_SHAPES, extra))} "
                           f"endpoint has `{extra}`")
            out += value_problems(who, ep, keys, target)
            if image:
                for key, why_not in target["image_refused_endpoint_keys"].items():
                    if key in ep and ep[key] != keys[key].get("default"):
                        out.append(f"{who}: `{key}` is not built by the {node['target']} image: "
                                   f"{why_not}; the node's C session carries it")
        zid = ep.get("zid")
        if role == "peer":
            if not isinstance(zid, str) or ZID_RE.fullmatch(zid) is None:
                out.append(f"{who}: zid is {zid!r}, not the lowercase hex of a zid (no leading 0, at most "
                           "32 digits)")
            elif zid in peer_zids:
                out.append(f"{who}: zid {zid} is declared twice")
            else:
                peer_zids.add(zid)
        if role == "commander":
            if not isinstance(zid, str) or ZID_RE.fullmatch(zid) is None:
                out.append(f"{who}: zid is {zid!r}, not the lowercase hex of a zid (no leading 0, at most "
                           "32 digits)")
            verbs = ep.get("verbs")
            named = [v.strip() for v in verbs.split(",")] if isinstance(verbs, str) else []
            for verb in named:
                if (zid, verb) in commanded:
                    out.append(f"{who}: zid {zid} is already a commander of `{verb}`: "
                               f"{condition_refusal(COMMANDER_CONDITIONS, 'one_pair')}")
                commanded.add((zid, verb))
            continue
        match = LOCATOR_RE.fullmatch(ep.get("locator", "")) if isinstance(ep.get("locator"), str) else None
        if match is None:
            out.append(f"{who}: locator {ep.get('locator')!r} is not <scheme>/<a.b.c.d>:<port> "
                       "or <scheme>/[<ipv6>]:<port>")
        else:
            if match["scheme"] not in target["schemes"]:
                out.append(f"{who}: scheme `{match['scheme']}` is not one of {', '.join(target['schemes'])}")
            elif role == "listen" and match["scheme"] not in target["listen_schemes"]:
                out.append(f"{who}: a `{match['scheme']}` listener is not built on {node['target']}: "
                           f"{target['listen_refused'][match['scheme']]}")
            elif role == "multicast" and match["scheme"] not in target["multicast_schemes"]:
                out.append(f"{who}: a group is `{'`, `'.join(target['multicast_schemes'])}`, not `{match['scheme']}`")
            elif role == "peer" and match["scheme"] not in target["peer_schemes"]:
                out.append(f"{who}: a peer held by its zid is dialled over "
                           f"`{'`, `'.join(target['peer_schemes'])}`, not `{match['scheme']}`: only "
                           "a secure channel proves the node that answered is the one the zid names "
                           "(decision D4 of docs/session-lifecycle-intent.md)")
            ip = locator_ip(match)
            if match["v6"] is not None and ip is None:
                out.append(f"{who}: locator {ep['locator']!r} has no IPv6 address in its brackets")
            elif ip is None or not 1 <= int(match["port"]) <= 65535:
                out.append(f"{who}: locator {ep['locator']!r} has an octet above 255 or with a "
                           "leading zero, or a port outside 1..65535")
            elif role == "multicast" and not ip.is_multicast:
                out.append(f"{who}: locator {ep['locator']!r} is not a group: a multicast address is "
                           "224.0.0.0 to 239.255.255.255, or ff00::/8")
    if held.get("commander") and not any(is_secure(ep) for ep in endpoints):
        out.append(condition_refusal(COMMANDER_CONDITIONS, "secure_channel"))
    out += identity_problems(data)
    if "MAX_PEER_NODES" in data.get("limits", {}) and held.get("peer", 0) > values["MAX_PEER_NODES"]:
        out.append(f"limits: MAX_PEER_NODES is {values['MAX_PEER_NODES']}, the declaration holds "
                   f"{held['peer']} peers by their zid")
    has_group = "multicast" in held

    seen: dict[str, set[str]] = {kind: set() for kind in ENTITY_KINDS}
    sample_sizes: dict[str, int] = {}
    mirrors: list[tuple[str, object]] = []
    queryables = subscribers = publishers = queriers = tokens = replays = 0
    for n, ent in enumerate(data.get("entity", []), 1):
        who = f"entity {n}"
        for extra in sorted(set(ent) - ENTITY_KEYS):
            out.append(f"{who}: `{extra}` is not a key of [[entity]]")
        kind = ent.get("kind")
        if kind not in ENTITY_KINDS:
            out.append(f"{who}: kind is {kind!r}, not one of {', '.join(ENTITY_KINDS)}")
            continue
        if kind not in target["entity_kinds"]:
            why_not = target["refused"].get(kind, "the target has no behaviour for it yet")
            out.append(f"{who}: a `{kind}` is not built on {node['target']}: {why_not}")
            continue
        if has_group and kind not in target["group_kinds"]:
            out.append(f"{who}: a `{kind}` is not carried by the group this node is a member of: "
                       f"{target['group_refused'][kind]}")
            continue
        tokens += kind == "liveliness-token"
        queryables += kind == "queryable"
        subscribers += kind == "subscriber"
        publishers += kind == "publisher"
        queriers += kind == "querier"
        replays += kind == "replay"
        shape = ENTITY_SHAPES[kind]
        for extra in sorted((set(ent) & ENTITY_KEYS) - set(shape["keys"]) - {"kind"}):
            out.append(f"{who}: a {kind} {shape['is']} and has no `{extra}` (only "
                       f"{' or '.join(f'a {k}' for k in owners(ENTITY_SHAPES, extra))} has `{extra}`)")
        for group in shape.get("one_of", []):
            stated = [k for k in group if k in ent]
            if len(stated) != 1:
                out.append(f"{who}: a {kind} {shape['is']}: state exactly one of "
                           f"{', '.join(f'`{k}`' for k in group)}" + (", not both" if stated else ""))
        out += value_problems(who, ent, shape["keys"], target)
        if has_group:
            for refused, why_not in target["group_refused_keys"].get(kind, {}).items():
                if refused in ent:
                    out.append(f"{who}: a {kind}'s `{refused}` is not carried by the group this node is "
                               f"a member of: {why_not}")
        if kind == "querier" and "verb" in ent and "key" not in ent:
            # The key is the generator's, and the longest one it can be is what the node must hold:
            # the declaration's limit when it states one, and otherwise what the key needs.
            unasked = verb_querier_problems(who, ent, data)
            out += unasked
            key = entity_key(ent)
            if unasked or key is None or value_problems(who, ent, shape["keys"], target):
                continue
            widest = verb_key(ent, WIDEST_ZID if ent["about"] == ABOUT_SELF else ent["about"])
            room = (values["MAX_KEYEXPR_BYTES"] if "MAX_KEYEXPR_BYTES" in data.get("limits", {})
                    else max(values["MAX_KEYEXPR_BYTES"], len(widest)))
            why = key_problem(widest, room)
        else:
            key = ent.get("key")
            why = key_problem(key, values["MAX_KEYEXPR_BYTES"]) if isinstance(key, str) else "is missing"
        # A subscription and a querier each keep their latest in a cell named by the key.
        cell_twin = {"subscriber": "querier", "querier": "subscriber"}.get(kind)
        if why:
            out.append(f"{who}: key {key!r} {why}")
        elif key in seen[kind]:
            out.append(f"{who}: key {key!r} is declared twice")
        elif cell_twin and key in seen[cell_twin]:
            out.append(f"{who}: key {key!r} names the cell of a {cell_twin} too, and a cell is named by one")
        else:
            seen[kind].add(key)
        if shape["keys"]["key"]["value"] == "key" and isinstance(key, str) and ("*" in key or "$" in key):
            out.append(f"{who}: a {kind} is on one key, and {key!r} is a pattern (`*` or `$`)")
        # What a cell keeps, by the key that names it, for the queryables that answer from it.
        kept = {"subscriber": "sample_bytes", "querier": "reply_bytes"}.get(kind)
        size = ent.get(kept) if kept else None
        if kept and isinstance(key, str) and isinstance(size, int) and not isinstance(size, bool):
            sample_sizes[key] = size
        if "from" in shape["keys"] and "from" in ent:
            mirrors.append((who, ent["from"]))
    for who, source in mirrors:
        if not isinstance(source, str) or source not in seen["subscriber"] | seen["querier"]:
            out.append(f"{who}: `from` is {source!r}, which is not the key of a subscription or a querier "
                       "of this node")
        elif sample_sizes.get(source, 0) > values["MAX_REPLY_PAYLOAD_BYTES"]:
            out.append(f"{who}: what {source!r} keeps is {sample_sizes[source]} bytes, more than a "
                       f"reply holds (MAX_REPLY_PAYLOAD_BYTES is {values['MAX_REPLY_PAYLOAD_BYTES']})")
    if publishers > target["max_publishers"]:
        out.append(f"{publishers} publishers; the {node['target']} target keeps the schedule of "
                   f"{target['max_publishers']} in the session's task cell")
    if replays > target["max_replays"]:
        out.append(f"{replays} replays; the {node['target']} target keeps the state of "
                   f"{target['max_replays']} in the session's task cell")
    out += sample_problems(data.get("sample", []), seen["replay"], target, values)
    if tokens > target["max_tokens"]:
        out.append(f"{tokens} liveliness tokens; the {node['target']} target declares at most "
                   f"{target['max_tokens']} in the declarations of a session establishing")
    if queriers > target["max_queriers"]:
        out.append(f"{queriers} queriers; the {node['target']} target keeps the schedule of "
                   f"{target['max_queriers']} in the session's task cell")
    stated = data.get("limits", {})
    pending = pending_need(data.get("entity", []))
    if "MAX_PENDING_QUERIES" in stated and isinstance(stated["MAX_PENDING_QUERIES"], int) \
            and stated["MAX_PENDING_QUERIES"] < pending:
        out.append(f"its queriers can have {pending} queries pending; the declaration states "
                   f"MAX_PENDING_QUERIES = {stated['MAX_PENDING_QUERIES']} (state at least {pending}, or "
                   "nothing, and it follows from the entities)")
    # The verbs a commander is granted are answered by one queryable more, under keys as long as
    # VERB_KEY_BYTES.
    verbs = verb_queryables(data)
    for name, need, what in (("MAX_QUERYABLES", queryables + verbs, "queryables"),
                             ("MAX_SUBSCRIPTIONS", subscribers, "subscriptions")):
        if name in stated and isinstance(stated[name], int) and stated[name] < need:
            out.append(f"{need} {what}; the declaration states {name} = {stated[name]} (state at least "
                       f"{need}, or nothing, and it follows from the entities)")
    if verbs and isinstance(stated.get("MAX_KEYEXPR_BYTES"), int) and stated["MAX_KEYEXPR_BYTES"] < VERB_KEY_BYTES:
        out.append(f"a commander's verbs are asked under keys of up to {VERB_KEY_BYTES} bytes; the "
                   f"declaration states MAX_KEYEXPR_BYTES = {stated['MAX_KEYEXPR_BYTES']} (state at least "
                   f"{VERB_KEY_BYTES}, or nothing, and it follows from the commanders)")
    # A node that states a closed key set is held to what the table can carry: canonical keys, concrete
    # publishers and tokens, no wildcard that nothing concrete meets, no entity twice.
    if states_closed_key_set(data):
        found = wz_key_set.validate(key_set_entities(data), values["MAX_KEYEXPR_BYTES"])
        if not found and "allow" in data:
            found = wz_key_set.validate_allows(
                data["allow"], key_set_entities(data), values["MAX_KEYEXPR_BYTES"], peer_zids_of(data)
            )
        out += [f"key set: {why}" for why in found]
    elif "allow" in data:
        out.append("allow: an allowance is over a closed key set; the node states `key-set = \"closed\"` "
                   "in [policy] or declares no [[allow]]")
    return out


def sample_body(sample: dict) -> bytes | None:
    """The bytes a valid sample records: its text's UTF-8, or its hex. `None` for neither."""
    if isinstance(sample.get("text"), str):
        return sample["text"].encode("utf-8")
    if isinstance(sample.get("hex"), str) and HEX_RE.fullmatch(sample["hex"]):
        return bytes.fromhex(sample["hex"])
    return None


def mutated_len(sample: dict, body_len: int) -> int:
    """How long a sample is once mutated: `wz_workload::mutation::Mutation::output_len`."""
    mutation = sample.get("mutation", "none")
    if mutation == "truncate" and isinstance(sample.get("keep"), int):
        return min(body_len, sample["keep"])
    if mutation == "extend" and isinstance(sample.get("count"), int):
        return body_len + sample["count"]
    return body_len


def sample_problems(samples: list, replays: set[str], target: dict, values: dict) -> list[str]:
    """Every reason the `[[sample]]` tables are not the samples of this node's replays: a key the
    shape does not have, a value outside its bounds, a sample of no replay or one put on a pattern,
    a sample or its mutated form longer than a put carries, a replay with no sample, more samples
    than the target holds."""
    out = []
    per_replay = {key: 0 for key in replays}
    for n, sample in enumerate(samples, 1):
        who = f"sample {n}"
        for extra in sorted(set(sample) - SAMPLE_KEYS):
            out.append(f"{who}: `{extra}` is not a key of [[sample]]")
        for group in SAMPLE_SHAPE["one_of"]:
            stated = [k for k in group if k in sample]
            if len(stated) != 1:
                out.append(f"{who}: a sample is recorded bytes: state exactly one of "
                           f"{', '.join(f'`{k}`' for k in group)}" + (", not both" if stated else ""))
        out += value_problems(who, sample, SAMPLE_SHAPE["keys"], target)
        replay = sample.get("replay")
        if replay not in per_replay:
            out.append(f"{who}: `replay` is {replay!r}, which is not the key of a replay of this node")
        else:
            per_replay[replay] += 1
        if "key" in sample:
            key = sample["key"]
            why = key_problem(key, values["MAX_KEYEXPR_BYTES"]) if isinstance(key, str) else "is not a string"
            if why:
                out.append(f"{who}: key {key!r} {why}")
            elif "*" in key or "$" in key:
                out.append(f"{who}: a sample is put on one key, and {key!r} is a pattern (`*` or `$`)")
        body = sample_body(sample)
        if body is not None:
            most = target["publish_max"]
            if len(body) > most:
                out.append(f"{who}: its bytes are {len(body)}, more than a put carries ({most})")
            elif mutated_len(sample, len(body)) > most:
                out.append(f"{who}: mutated, its bytes are {mutated_len(sample, len(body))}, more than a "
                           f"put carries ({most})")
    for key, count in sorted(per_replay.items()):
        if count == 0:
            out.append(f"replay {key!r} has no sample: give it [[sample]] tables with replay = {key!r}")
    if len(samples) > target["max_samples"]:
        out.append(f"{len(samples)} samples; the target holds {target['max_samples']} in the image")
    return out


def pending_need(entities: list) -> int:
    """The queries a node's queriers can have pending at once: each is asked every period and stays
    until its final or its deadline, so a querier holds the periods that fit in its timeout, and the
    row a late final of the last still holds. Entities that do not validate count for nothing."""
    total = 0
    for ent in entities:
        if ent.get("kind") != "querier":
            continue
        period, timeout = ent.get("period_ms"), ent.get("timeout_ms")
        if all(isinstance(v, int) and not isinstance(v, bool) and v >= 1 for v in (period, timeout)):
            total += -(-timeout // period) + 1
    return total


# The longest key a lifecycle verb is asked under, `@/<zid>/client/session/reset/<generation>/<peer>`
# (the generation is the chunk before the peer, as `lifecycle_wire::VerbKey` reads it) with a zid of
# sixteen bytes and the largest generation: what a node that names a commander must hold as one key
# (`MAX_KEYEXPR_BYTES`), since the query and its reply are under that key.
VERB_KEY_BYTES = len("@/" + "f" * 32 + "/client/session/reset/" + str(2**64 - 1) + "/" + "f" * 32)


def verb_queryables(data: dict) -> int:
    """The queryables the lifecycle verbs take: one, `@/<zid>/client/session/**`, for a node that
    names a commander (any input)."""
    return int(any(isinstance(ep, dict) and ep.get("role") == "commander"
                   for ep in data.get("endpoint", [])))


def budgets(data: dict, decl: dict) -> dict[str, int]:
    """The budgets a node's build is given: what the declaration states, and the ones its entities
    and its commanders decide (`MAX_QUERYABLES`, `MAX_SUBSCRIPTIONS`, `MAX_PENDING_QUERIES`,
    `MAX_PEER_NODES`, `MAX_KEYEXPR_BYTES`) when the image's own is below what they need and the
    declaration does not state one. Valid input only: `validate` ran first."""
    target = TARGETS[data["node"]["target"]]
    stated = dict(data.get("limits", {}))
    values, _ = limit_values(decl, stated, image_limits(target))
    entities = data.get("entity", [])
    verbs = verb_queryables(data)
    needs = {
        "MAX_QUERYABLES": sum(1 for e in entities if e["kind"] == "queryable") + verbs,
        "MAX_SUBSCRIPTIONS": sum(1 for e in entities if e["kind"] == "subscriber"),
        "MAX_PENDING_QUERIES": pending_need(entities),
        "MAX_PEER_NODES": sum(1 for ep in data["endpoint"] if ep["role"] == "peer"),
        "MAX_KEYEXPR_BYTES": max([VERB_KEY_BYTES if verbs else 0]
                                 + [len(verb_key(e, WIDEST_ZID if e["about"] == ABOUT_SELF else e["about"]))
                                    for e in entities if e["kind"] == "querier" and "verb" in e]),
    }
    for name, need in needs.items():
        if name not in stated and need > values[name]:
            stated[name] = need
    return dict(sorted(stated.items()))


def digest(name: str, directory: pathlib.Path = NODES) -> str:
    """The SHA-256 of the declaration file's bytes, lower-case hex: what a built node says it was
    built from, so a declaration edited after the build is a difference a tool can see."""
    return hashlib.sha256((directory / f"{name}.toml").read_bytes()).hexdigest()


def states_closed_key_set(data: dict) -> bool:
    """Whether the node states the `key-set` policy as `closed`."""
    stated = data.get("policy", {})
    return isinstance(stated, dict) and stated.get("key-set") == "closed"


def peer_zids_of(data: dict) -> set[str]:
    """The zids the node declares as `peer` endpoints: the peers it may allow something."""
    return {ep.get("zid") for ep in data.get("endpoint", []) if isinstance(ep, dict) and ep.get("role") == "peer"}


def key_set_entities(data: dict) -> list[dict]:
    """The node's entities as the key set sees them: a kind and a key. An entity that is not a table
    counts for nothing here; `validate` has already said so. A replay is not a declaration: what the
    key set sees of it is the keys its samples put on, each a publisher's (once, and not again where
    a publisher of the node already puts on it)."""
    entities = [e for e in data.get("entity", []) if isinstance(e, dict)]
    rows = [{"kind": e.get("kind"), "key": entity_key(e)} for e in entities if e.get("kind") != "replay"]
    put = {row["key"] for row in rows if row["kind"] == "publisher"}
    for sample in data.get("sample", []):
        if not isinstance(sample, dict):
            continue
        key = sample.get("key", sample.get("replay"))
        if isinstance(key, str) and key not in put:
            put.add(key)
            rows.append({"kind": "publisher", "key": key})
    return rows


def key_set_lines(data: dict) -> list[str]:
    """The module `key_set` of the node's `declared.rs`: its table when it states a closed key set
    (the `key-set` policy; the entities it declares are the keys), and nothing when it does not.
    A node that is open has no table to adopt, and the closed key set is code a build has only with
    the `key-set-closed` feature of `wz-session-core`, so a module that names it would not compile
    in the open build. Valid input only."""
    if not states_closed_key_set(data):
        return []
    entities = key_set_entities(data)
    allows = data.get("allow", [])
    allowance = wz_key_set.build_allowance(entities, allows) if allows else None
    return wz_key_set.table_lines(wz_key_set.build(entities), closed=True, allowance=allowance)


# The module the generated publisher constants are written in: `wz_session_mcu::slot_publisher`
# re-exports the workload's `Process` and `Fill`, so a node's image names one crate for them.
PUBLISHER = "wz_session_mcu::slot_publisher"


def gap_of(publisher: dict) -> int:
    """The gap of a valid publisher's arrivals, in nanoseconds: its period, or its rate's gap."""
    if "period_ms" in publisher:
        return publisher["period_ms"] * 1_000_000
    gap, _ = rate_gap_ns(publisher["rate_per_s"])
    return gap


def process_literal(publisher: dict) -> str:
    """The `Process` of a valid publisher, as Rust: the gap is the periodic gap, the Poisson mean
    or the gap between bursts, as the driver's `stream::schedule` reads the same keys."""
    gap = gap_of(publisher)
    arrivals = publisher.get("arrivals", "periodic")
    if arrivals == "poisson":
        return f"{PUBLISHER}::Process::Poisson {{ mean_gap_nanos: {gap}, seed: {publisher['arrival_seed']} }}"
    if arrivals == "burst":
        return f"{PUBLISHER}::Process::Burst {{ size: {publisher['burst']}, gap_nanos: {gap} }}"
    return f"{PUBLISHER}::Process::Periodic {{ gap_nanos: {gap} }}"


def body_literal(publisher: dict) -> str:
    """The bytes of each put of a valid publisher and the fill they are made with, as Rust: `None`
    for a document, whose bytes the image takes from its body pool."""
    if "document_bytes" in publisher:
        return f"{publisher['document_bytes']}, None"
    fill = publisher.get("fill", "counter")
    made = {"zero": "Zero", "counter": "Counter"}.get(fill) or f"Seeded {{ seed: {publisher['seed']} }}"
    return f"{publisher['payload_bytes']}, Some({PUBLISHER}::Fill::{made})"


# The module the generated replay constants are written in: `wz_session_mcu::slot_replay`
# re-exports the workload's `Timing` and `Mutation`.
REPLAY = "wz_session_mcu::slot_replay"


def mutation_literal(sample: dict) -> str:
    """The `Mutation` of a valid sample, as Rust, from the driver's words."""
    mutation = sample.get("mutation", "none")
    if mutation == "flip_bit":
        return f"{REPLAY}::Mutation::FlipBit {{ at: {sample['at_bit']} }}"
    if mutation == "truncate":
        return f"{REPLAY}::Mutation::Truncate {{ to: {sample['keep']} }}"
    if mutation == "extend":
        return f"{REPLAY}::Mutation::Extend {{ count: {sample['count']}, seed: {sample['seed']} }}"
    if mutation == "scramble":
        return f"{REPLAY}::Mutation::Scramble {{ seed: {sample['seed']} }}"
    return f"{REPLAY}::Mutation::None"


def replay_rows(data: dict) -> tuple[list[str], list[str]]:
    """The generated rows of a valid node's replays and of their samples, every replay's samples
    together and in the order written, so a replay is a range of the samples."""
    replays, samples = [], []
    for replay in (e for e in data.get("entity", []) if e["kind"] == "replay"):
        own = [s for s in data.get("sample", []) if s["replay"] == replay["key"]]
        timing = "Capture" if replay.get("timing", "declared") == "capture" else "Declared"
        replays.append(
            f"({rust_string(replay['key'])}, {REPLAY}::Timing::{timing}, {replay.get('gap_ms', 100)}, "
            f"{rust_string(replay.get('speed', '1'))}, {replay.get('max_gap_ms', 10_000)}, "
            f"{len(samples)}, {len(own)})")
        for sample in own:
            at = sample.get("captured_at_ms")
            body = ", ".join(str(b) for b in sample_body(sample))
            samples.append(
                f"({rust_string(sample.get('key', replay['key']))}, &[{body}], "
                f"{'None' if at is None else f'Some({at})'}, {mutation_literal(sample)})")
    return replays, samples


def verbs_of(commander: dict) -> list[str]:
    """The lifecycle verbs a `commander` endpoint names, as written (valid input only)."""
    return [verb.strip() for verb in commander["verbs"].split(",")]


def commander_rows(commanders: list[dict]) -> list[str]:
    """The lines of the lists of commanders, one per verb, in declaration order (decision D12): the
    sixteen bytes of each zid, the little-endian bytes of the number its hex spells, which is the
    form a key's proof gives. None when the node names no commander, so a node that names none has
    no list for the image to read."""
    if not commanders:
        return []
    rows = []
    for verb in COMMANDER_VERBS:
        zids = [
            "[" + ", ".join(str(b) for b in int(ep["zid"], 16).to_bytes(16, "little")) + "]"
            for ep in commanders
            if verb in verbs_of(ep)
        ]
        rows += [
            f"/// The nodes whose key may command `{verb}` of this node in band (decision D12), each as the",
            "/// sixteen bytes of its zid.",
            f"pub const COMMANDERS_{verb.upper()}: [[u8; 16]; {len(zids)}] = [{', '.join(zids)}];",
        ]
    return rows


def emit(name: str, data: dict, declaration_sha256: str) -> str:
    """The `declared.rs` the node's code includes. Valid input only: `validate` ran first."""
    dialed = [ep["locator"] for ep in data["endpoint"] if ep["role"] == "dial"]
    dials = ", ".join(rust_string(locator) for locator in dialed)
    peers = [(ep["zid"], ep["locator"]) for ep in data["endpoint"] if ep["role"] == "peer"]
    peer_nodes = ", ".join(
        f"([{', '.join(str(b) for b in int(zid, 16).to_bytes(16, 'little'))}], {rust_string(locator)})"
        for zid, locator in peers
    )
    secure = any(is_secure(ep) for ep in data["endpoint"])
    # The nodes that may command each lifecycle verb in band (decision D12). Generated only when the
    # node names a commander: the image reads them under a feature that is on exactly then.
    commanders =[ep for ep in data["endpoint"] if ep["role"] == "commander"]
    listens = [ep for ep in data["endpoint"] if ep["role"] == "listen"]
    listen_at = listens[0]["locator"] if listens else ""
    accepts = listens[0]["accepts"] if listens else 0
    at = LOCATOR_RE.fullmatch(listen_at) if listens else None
    listen_addr = rust_ip(at)
    listen_port = int(at["port"]) if at else 0
    groups = [ep for ep in data["endpoint"] if ep["role"] == "multicast"]
    group_at = groups[0]["locator"] if groups else ""
    members = groups[0]["members"] if groups else 0
    group_ttl = groups[0].get("ttl") if groups else None
    gat = LOCATOR_RE.fullmatch(group_at) if groups else None
    group_addr = rust_ip(gat)
    group_port = int(gat["port"]) if gat else 0
    every = data.get("entity", [])
    entities = [(e["key"], e["document_bytes"]) for e in every if e["kind"] == "queryable" and "from" not in e]
    docs = ", ".join(f"({rust_string(k)}, {b})" for k, b in entities)
    subscribed = [(e["key"], e["sample_bytes"]) for e in every if e["kind"] == "subscriber"]
    cells = ", ".join(f"({rust_string(k)}, {b})" for k, b in subscribed)
    queriers = [e for e in every if e["kind"] == "querier"]
    # A querier about `self` is generated as the key up to its last chunk, which the node ends with
    # its own zid when it runs (`QUERIED_ABOUT_SELF`).
    about_self = [e.get("about") == ABOUT_SELF and "verb" in e for e in queriers]
    queried = [(verb_key(e, "") if itself else entity_key(e), e["period_ms"], e["timeout_ms"],
                e["reply_bytes"]) for e, itself in zip(queriers, about_self)]
    asks = ", ".join(f"({rust_string(k)}, {p}, {t}, {b})" for k, p, t, b in queried)
    # The cells are the subscriptions' and then the queriers', in the order the declaration has them.
    place = {k: at for at, k in enumerate([k for k, _ in subscribed] + [entity_key(e) for e in queriers])}
    mirrored = [(e["key"], place[e["from"]]) for e in every if e["kind"] == "queryable" and "from" in e]
    mirrors = ", ".join(f"({rust_string(k)}, {at})" for k, at in mirrored)
    published = [e for e in every if e["kind"] == "publisher"]
    pubs = ", ".join(f"({rust_string(e['key'])}, {process_literal(e)}, {body_literal(e)})" for e in published)
    replayed, samples = replay_rows(data)
    alive = [e["key"] for e in every if e["kind"] == "liveliness-token"]
    token_keys = ", ".join(rust_string(k) for k in alive)
    # The constants of a plane the node does not have are not generated: the node's code reads them
    # only under the feature that plane is built with, which is on exactly when the declaration has
    # it, so a constant generated without it would be one the build never reads.
    listener = [
        "/// The address and port the listening locator names.",
        "pub const LISTEN_ADDR: core::net::IpAddr =",
        f"    {listen_addr};",
        f"pub const LISTEN_PORT: u16 = {listen_port};",
    ] if listens else []
    group = [
        "/// The locator of the group, the address and port it names, the hop limit of what the node",
        "/// sends (`None`: the kernel's own, which zenoh leaves when no `ttl` is stated) and how many",
        "/// members of the group it tracks at once.",
        f"pub const GROUP: &str = {rust_string(group_at)};",
        "pub const GROUP_ADDR: core::net::IpAddr =",
        f"    {group_addr};",
        f"pub const GROUP_PORT: u16 = {group_port};",
        f"pub const GROUP_TTL: Option<u8> = {'None' if group_ttl is None else f'Some({group_ttl})'};",
        f"pub const MEMBERS: usize = {members};",
    ] if groups else []
    commander_lines = commander_rows(commanders)
    listen_tls = bool(listens) and listen_at.startswith("tls/")
    # The secure sessions the node holds at once, which its channel's arena is sized for: a `tls`
    # router it dials, its peers (each `tls`) and the sessions a `tls` listener takes.
    secure_sessions = (sum(d.startswith("tls/") for d in dialed) + len(peers)
                       + (accepts if listen_tls else 0))
    channel = [
        "/// The secure sessions the node holds at once, which its channel's arena is sized for: a",
        "/// `tls` router it dials, its peers and the sessions its `tls` listener takes.",
        f"pub const SECURE_SESSIONS: usize = {secure_sessions};",
        "/// The files of the identity the device was provisioned with (its certificate chain and the",
        "/// certificate's private key, PEM), or `None` for a node that makes its own key when it starts.",
        "pub const IDENTITY: Option<(&core::ffi::CStr, &core::ffi::CStr)> = "
        + (f"Some((c{rust_string(data['identity']['certificate'])}, "
           f"c{rust_string(data['identity']['private_key'])}));" if "identity" in data else "None;"),
    ] if secure else []
    querier = [
        "/// The queriers: (key, the period and the timeout in milliseconds, the bytes of a reply each",
        "/// keeps).",
        f"pub const QUERIED: [(&str, u32, u32, usize); {len(queried)}] = [{asks}];",
        "/// Which queriers ask a lifecycle verb about the node itself: each such key is generated up",
        "/// to its last chunk, which the node ends with its own zid when it runs.",
        f"pub const QUERIED_ABOUT_SELF: [bool; {len(queried)}] = "
        f"[{', '.join('true' if s else 'false' for s in about_self)}];",
    ] if queried else []
    return "\n".join(
        [
            f"// {wz_config.SPDX}",
            f"// {wz_config.COPYRIGHT}",
            "",
            f"// GENERATED from the node declaration {name}.toml (DECLARATION_SHA256 below) by",
            "// scripts/lib/wz_node.py. Do not edit: a change is made in the declaration and generated again.",
            "",
            f"pub const NODE_ID: &str = {rust_string(name)};",
            "/// The digest of the declaration file this was generated from; the node's facts note carries it.",
            f"pub const DECLARATION_SHA256: &str = {rust_string(declaration_sha256)};",
            "/// The routers the node dials, as locators.",
            f"pub const DIALS: usize = {len(dialed)};",
            f"pub const DIALED: [&str; {len(dialed)}] = [{dials}];",
            "/// The peers the node holds by their zid beside the router it dials, each as the sixteen bytes",
            "/// of the zid and the locator it may be found at (decision D7, the third transport).",
            f"pub const PEERS: usize = {len(peers)};",
            f"pub const PEER_NODES: [([u8; 16], &str); {len(peers)}] = [{peer_nodes}];",
            "/// Whether a dialled endpoint, a peer or the listening endpoint is `tls/`, which the node's",
            "/// `tls` feature must be built for.",
            f"pub const TLS: bool = {'true' if secure else 'false'};",
            *channel,
            "/// Whether the node names a commander: it binds the lifecycle verbs in band (decision D12),",
            "/// which the node's `verbs` feature must be built for.",
            f"pub const VERBS: bool = {'true' if commanders else 'false'};",
            *commander_lines,
            "/// Whether the node takes lifecycle commands on its standard input and answers each on its",
            "/// standard output (`[node] control = \"pipe\"`), which the node's `control` feature must be",
            "/// built for.",
            f"pub const CONTROL: bool = {'true' if data['node'].get('control') == 'pipe' else 'false'};",
            "/// Whether the node listens, the locator it listens on (empty when it does not) and how many",
            "/// sessions a peer opened it holds at once.",
            f"pub const LISTENS: bool = {'true' if listens else 'false'};",
            f"pub const LISTEN: &str = {rust_string(listen_at)};",
            f"pub const ACCEPTS: usize = {accepts};",
            "/// Whether the listening locator is `tls/`, which the node's `listen-tls` feature must be",
            "/// built for.",
            f"pub const LISTEN_TLS: bool = {'true' if listen_tls else 'false'};",
            *listener,
            "/// The sessions the node holds at most: the ones it dials, the peers it holds by their zid and",
            "/// the ones a peer opened.",
            "pub const SESSIONS: usize = DIALS + PEERS + ACCEPTS;",
            "/// Whether the node is a member of a multicast group.",
            f"pub const GROUPS: usize = {len(groups)};",
            *group,
            "/// The queryables the node declares, and the documents they answer with: (key, bytes).",
            f"pub const DOCS: usize = {len(entities)};",
            f"pub const DOCUMENTS: [(&str, usize); {len(entities)}] = [{docs}];",
            "/// The subscriptions the node declares, and the bytes of a payload each keeps: (key, bytes).",
            f"pub const SUBSCRIBERS: usize = {len(subscribed)};",
            f"pub const SUBSCRIPTIONS: [(&str, usize); {len(subscribed)}] = [{cells}];",
            "/// The liveliness tokens the node declares on every session, by key.",
            f"pub const TOKENS: usize = {len(alive)};",
            f"pub const TOKEN_KEYS: [&str; {len(alive)}] = [{token_keys}];",
            "/// The queriers the node runs.",
            f"pub const QUERIERS: usize = {len(queried)};",
            *querier,
            "/// The cells that keep a latest value: the subscriptions' and then the queriers'.",
            f"pub const CELLS: usize = {len(subscribed) + len(queried)};",
            "/// The most bytes any cell keeps: the size of every cell the node holds.",
            f"pub const SAMPLE_MAX: usize = {max([b for _, b in subscribed] + [b for _, _, _, b in queried], default=1)};",
            "/// The queryables that answer from a cell: (key, index into the cells).",
            f"pub const MIRRORS: usize = {len(mirrored)};",
            f"pub const MIRRORED: [(&str, usize); {len(mirrored)}] = [{mirrors}];",
            "/// The publishers: (key, when its puts are due, the bytes of each put and the fill they are",
            "/// made with, or `None` for a document of that many bytes).",
            f"pub const PUBLISHERS: usize = {len(published)};",
            f"pub const PUBLISHED: [(&str, {PUBLISHER}::Process, usize, Option<{PUBLISHER}::Fill>); "
            f"{len(published)}] = [{pubs}];",
            "/// The replays: (key, timing, the declared gap in milliseconds, the speed as written, the",
            "/// ceiling of a gap in milliseconds, the first of its samples, how many).",
            f"pub const REPLAYS: usize = {len(replayed)};",
            f"pub const REPLAYED: [(&str, {REPLAY}::Timing, u64, &str, u64, usize, usize); {len(replayed)}] = "
            f"[{', '.join(replayed)}];",
            "/// The replays' samples, each replay's together: (key, bytes, capture time in milliseconds,",
            "/// mutation).",
            f"pub const REPLAY_SAMPLES: [(&str, &[u8], Option<u64>, {REPLAY}::Mutation); {len(samples)}] = "
            f"[{', '.join(samples)}];",
            "",
            *([*key_set_lines(data), ""] if states_closed_key_set(data) else []),
        ]
    )


def load(name: str, decl: dict, directory: pathlib.Path = NODES, image: bool = True) -> dict:
    data = wz_config.read_decl_toml((directory / f"{name}.toml").read_text(encoding="utf-8"))
    problems = validate(name, data, decl, image)
    if problems:
        raise ValueError(f"{name}: " + "; ".join(problems))
    return data


def env_lines(data: dict, decl: dict) -> list[str]:
    return [f"WZ_LIMIT_{k}={v}" for k, v in budgets(data, decl).items()]


def policy_lines(data: dict, decl: dict) -> list[str]:
    """The policies a node states, as the environment its build reads (`WZ_POLICY_<NAME>`), in the
    catalogue's order. A policy it does not state is left out, which is upstream's. Valid input
    only: `validate` ran first."""
    stated = data.get("policy", {})
    return [
        f"{pol['kconfig']}={stated[pol['id']]}" for pol in decl["policies"] if pol["id"] in stated
    ]


# What a dialled endpoint's scheme asks of the device, by name from the facilities of
# `deploy/wz-config.toml`. `tls` rides a TCP stream, so it asks for the same socket.
SCHEME_FACILITIES = {"tcp": "sockets-tcp", "tls": "sockets-tcp", "udp": "sockets-udp"}


def features_of(data: dict) -> list[str]:
    """The cargo features a node is built with: `declared`, `tls` exactly when a dialled endpoint, a
    peer or the listening endpoint is `tls/` (which the node's own `const` assertion holds again),
    `get` for a node that asks (and only such a node: the layer's queries and the pending table are
    not in any other), `token` for a node that declares a liveliness token, `listen` for a node that
    has a port to listen on and `listen-tls` when that port is `tls/`, and `verbs` for a node that
    names a commander (the verbs it binds in band), and the feature of its `[node] control` channel
    (`control` for a `pipe`)."""
    tls = any(is_secure(ep) for ep in data["endpoint"])
    asks = any(e["kind"] == "querier" for e in data.get("entity", []))
    alive = any(e["kind"] == "liveliness-token" for e in data.get("entity", []))
    listens = [ep for ep in data["endpoint"] if ep["role"] == "listen"]
    listen_tls = any(is_secure(ep) for ep in listens)
    grouped = any(ep["role"] == "multicast" for ep in data["endpoint"])
    commands = any(ep["role"] == "commander" for ep in data["endpoint"])
    control = TARGETS[data["node"]["target"]].get("control_features", {}).get(data["node"].get("control"))
    return (["declared"] + (["tls"] if tls else []) + (["get"] if asks else [])
            + (["token"] if alive else []) + (["listen"] if listens else [])
            + (["listen-tls"] if listen_tls else [])
            + (["multicast"] if grouped else []) + (["verbs"] if commands else [])
            + ([control] if control else []))


def resolve(name: str, decl: dict, directory: pathlib.Path = NODES) -> dict:
    """What the entry needs of one registered node, or the reason it cannot have it: the
    declaration validates for its target, and the tracked generated file is the one this
    declaration generates now (a build that read a stale one would build what the file said and
    not what the declaration says).

    `features` are the cargo features the node is built with (`tls` exactly when its endpoint is
    `tls/`, which the node's own `const` assertion holds again), `limits` the budgets it states as
    the environment the build reads, `facilities` what its endpoints ask of the device, and
    `requires` and `may_require` what the node asks of it on every run and on some (T9).
    """
    data = load(name, decl, directory)
    sha = digest(name, directory)
    generated = generated_path(name, directory)
    if not generated.is_file() or generated.read_text(encoding="utf-8") != emit(name, data, sha):
        raise ValueError(f"{name}: {generated.name} is missing or stale: regenerate it with --write")
    source = (directory / f"{name}.toml").read_bytes()
    if hashlib.sha256(source).hexdigest() != sha:
        raise ValueError(f"{name}: the declaration changed while it was read")
    return {**view_of(name, data, sha, generated, decl), "source": source}


def read_file(path: pathlib.Path, decl: dict, image: bool = True) -> tuple[str, dict, bytes]:
    """A declaration that is not in the registry: its bytes, read once, and what they say, validated
    exactly as a registered one is. Its name is the file's (`<id>.toml`, which `[node] id` must
    match), so a node is named by what it declares and not by where it was put."""
    blob = path.read_bytes()
    name = path.stem
    try:
        data = wz_config.read_decl_toml(blob.decode("utf-8"))
    except (UnicodeDecodeError, ValueError) as err:
        raise ValueError(f"{name}: not a TOML declaration: {err}") from err
    problems = validate(name, data, decl, image)
    if problems:
        raise ValueError(f"{name}: " + "; ".join(problems))
    return name, data, blob


def resolve_file(path: pathlib.Path, decl: dict, work: pathlib.Path) -> dict:
    """What the entry needs of a declaration given as a file, the registry's twin: the same
    validation, and the generated constants written into `work` (a directory the caller owns for
    the build) instead of being held to a tracked copy. The node is identified by the SHA-256 of
    the bytes read, which is what the built file carries and the package holds the declaration to.
    `source` is those bytes, which the package carries beside the node."""
    name, data, blob = read_file(path, decl)
    sha = hashlib.sha256(blob).hexdigest()
    generated = work / f"{name}.rs"
    generated.write_text(emit(name, data, sha), encoding="utf-8")
    return {**view_of(name, data, sha, generated, decl), "source": blob}


def view_of(name: str, data: dict, sha: str, generated: pathlib.Path, decl: dict) -> dict:
    """The build's view of a validated declaration, however it was given."""
    # A commander is a zid and no place, so only the endpoints that have a locator open a socket.
    schemes = [LOCATOR_RE.fullmatch(ep["locator"])["scheme"] for ep in data["endpoint"] if "locator" in ep]
    facilities = {SCHEME_FACILITIES[s] for s in schemes}
    if any(ep["role"] == "multicast" for ep in data["endpoint"]):
        # A group is a UDP socket that has joined it: the socket option is a facility of its own.
        facilities.add("multicast")
    facilities = sorted(facilities)
    # The node's configuration is the declaration, so what it asks for at start is known: the
    # target's own needs, every endpoint's socket, and the files of a provisioned identity, which it
    # reads when it starts. A group's interface listing and the secure channel's time of day are the
    # facilities a run may or may not ask for.
    target = TARGETS[data["node"]["target"]]
    provisioned = {"filesystem"} if "identity" in data else set()
    requires = sorted(set(target["os_always"]) | set(facilities) | provisioned)
    grouped = any(ep["role"] == "multicast" for ep in data["endpoint"])
    secure = any(is_secure(ep) for ep in data["endpoint"])
    may = (set(target["group_may"]) if grouped else set()) | (set(target["tls_may"]) if secure else set())
    may_require = sorted(may - set(requires))
    unknown = [f for f in requires + may_require if f not in wz_config.OS_FACILITIES]
    if unknown:
        raise ValueError(f"{name}: the facilities {', '.join(unknown)} that it asks for are not "
                         "in the facility vocabulary of scripts/lib/wz_config.py")
    return {
        "id": name,
        "target": data["node"]["target"],
        "declaration_sha256": sha,
        "generated": generated,
        "features": features_of(data),
        "limits": dict(line.split("=", 1) for line in env_lines(data, decl)),
        "policies": dict(line.split("=", 1) for line in policy_lines(data, decl)),
        "facilities": facilities,
        "requires": requires,
        "may_require": may_require,
    }


def vocabulary(target_id: str, decl: dict) -> dict:
    """What a target builds, as data a consumer reads before it writes a declaration: the schema
    number, each endpoint role and entity kind with its keys and their bounds resolved to this
    target's numbers (a word the target does not build carries the reason instead), the conditions
    an endpoint role is held to beyond its keys, each with the text of its refusal, the groups of
    keys a word states exactly one of each (`one_of`, a list of lists), what a group carries (and
    the keys of a kind it carries that it does not), and the budgets and policies a declaration may state with the values a node gets when it
    states none. Made from the tables `validate` reads, so it cannot say a target builds what the
    target refuses."""
    target = TARGETS[target_id]
    bounds = {"integer": ("min", "max"), "rate": ("min_gap_ns", "max_gap_ns")}

    def resolved(keys: dict) -> dict:
        return {key: {**spec, **{name: bound(target, spec[name]) for name in bounds.get(spec["value"], ())}}
                for key, spec in keys.items()}

    schemes = {"dial": target["schemes"], "listen": target["listen_schemes"],
               "multicast": target["multicast_schemes"], "peer": target["peer_schemes"],
               "commander": ()}
    endpoints = {}
    for role, shape in ENDPOINT_SHAPES.items():
        why_not = role_refusal(target, role)
        if why_not is not None:
            endpoints[role] = {"built": False, "reason": why_not}
            continue
        entry = {"built": True, "max": target["endpoint_limits"][role], "schemes": list(schemes[role]),
                 "keys": resolved(shape["keys"])}
        if role == "listen":
            entry["refused_schemes"] = dict(target["listen_refused"])
        image_refused = {key: why_not for key, why_not in target["image_refused_endpoint_keys"].items()
                         if key in shape["keys"]}
        if image_refused:
            entry["image_refused_keys"] = image_refused
        if "conditions" in shape:
            entry["conditions"] = [dict(c) for c in shape["conditions"]]
        endpoints[role] = entry
    limits, _ = limit_values(decl, {}, image_limits(target))
    entities = {}
    for kind, shape in ENTITY_SHAPES.items():
        if kind not in target["entity_kinds"]:
            entities[kind] = {"built": False,
                              "reason": target["refused"].get(kind, "the target has no behaviour for it yet")}
            continue
        count = ({"max": target[shape["count"]["max"]]} if "max" in shape["count"]
                 else {"limit": shape["count"]["limit"], "default": limits[shape["count"]["limit"]]})
        entry = {"built": True, "is": shape["is"], "count": count, "keys": resolved(shape["keys"])}
        if "one_of" in shape:
            entry["one_of"] = [list(group) for group in shape["one_of"]]
        if kind in target["group_refused_keys"]:
            entry["group_refused_keys"] = dict(target["group_refused_keys"][kind])
        entities[kind] = entry
    policies = {pol["id"]: ["on", "off"] if pol["kind"] == "bool" else list(pol["choices"])
                for pol in decl["policies"]}
    return {
        "vocabulary_schema": VOCABULARY_SCHEMA,
        "schema": DECLARATION_SCHEMA,
        "target": target_id,
        "endpoints": endpoints,
        "entities": entities,
        "samples": {"of": "replay", "is": "the tables `[[sample]]`, each naming its replay by its key",
                    "count": {"max": target["max_samples"]}, "keys": resolved(SAMPLE_SHAPE["keys"]),
                    "one_of": [list(group) for group in SAMPLE_SHAPE["one_of"]]},
        "group": {"carries": sorted(target["group_kinds"]), "refused": dict(sorted(target["group_refused"].items()))},
        "limits": dict(sorted(limits.items())),
        "policies": policies,
        "identity": {"is": "the table `[identity]`: the files the device was provisioned with, read "
                           "when the node starts; without it the node makes its own key then",
                     "keys": dict(IDENTITY_KEYS), "requires": "a `tls` router, peer or listener",
                     "zid": IDENTITY_ZID, "zid_tool": IDENTITY_ZID_TOOL,
                     "make": IDENTITY_MAKE, "makes": IDENTITY_MAKES},
        "verdicts": {"is": "what the node says of each reply a querier keeps when the querier's "
                           "key is a lifecycle verb's, `@/<zid>/<whatami>/session/<verb>/<peer>` "
                           "(`reset/<generation>/<peer>`, `open/passive/<peer>`): the reply's "
                           "verdict, read by the node, so the reply's bytes need no second reader",
                     "key": VERB_QUERIER_KEY,
                     "line": VERDICT_LINE, "unreadable": VERDICT_UNREADABLE,
                     "words": {verb: list(words) for verb, words in VERDICT_WORDS_OF.items()},
                     "means": dict(VERDICT_MEANS), "reasons": list(REFUSAL_REASONS)},
        "control": {"is": "the key `control` of `[node]`: a channel the node takes lifecycle commands "
                          "on beside the verbs asked in band, held by whoever started the process "
                          "(decision D7); without the key the node has none",
                    "key": "control",
                    "words": {word: control_entry(target, word) for word in CONTROL_WORDS}},
    }


def control_entry(target: dict, word: str) -> dict:
    """What the vocabulary says of the control channel `word` on `target`: the reason it is not built,
    or what it means, the lines it takes, the bytes of a line, what it writes on each stream and the
    words of an error."""
    why_not = control_refusal(target, word)
    if why_not is not None:
        return {"built": False, "reason": why_not}
    return {"built": True, "is": CONTROL_WORDS[word], "commands": list(CONTROL_COMMANDS),
            "line_bytes": CONTROL_LINE_BYTES, **CONTROL_PIPE, "errors": list(CONTROL_ERRORS)}


def generated_path(name: str, directory: pathlib.Path = NODES) -> pathlib.Path:
    return directory / "generated" / f"{name}.rs"


def check(decl: dict, directory: pathlib.Path = NODES) -> int:
    """Every declaration validates and its generated file, which the image gates build, is current."""
    files = sorted(directory.glob("*.toml")) if directory.is_dir() else []
    bad = 0
    for path in files:
        try:
            data = load(path.stem, decl, directory)
        except (ValueError, OSError) as err:
            print(f"  wz-node FAIL: {err}", file=sys.stderr)
            bad += 1
            continue
        out = generated_path(path.stem, directory)
        if not out.is_file() or out.read_text(encoding="utf-8") != emit(path.stem, data, digest(path.stem, directory)):
            print(f"  wz-node FAIL: {out.name} is missing or stale: regenerate it with --write", file=sys.stderr)
            bad += 1
    expected = {generated_path(p.stem, directory).name for p in files}
    gen = directory / "generated"
    for stray in sorted(p.name for p in gen.glob("*.rs")) if gen.is_dir() else []:
        if stray not in expected:
            print(f"  wz-node FAIL: generated/{stray} has no declaration", file=sys.stderr)
            bad += 1
    print(f"wz-node: {len(files)} node declaration(s), {len(files) - bad} valid and current")
    return 1 if bad else 0


def write(decl: dict, directory: pathlib.Path = NODES) -> int:
    """Generate every declaration's file; a declaration that does not validate writes nothing."""
    files = sorted(directory.glob("*.toml")) if directory.is_dir() else []
    for path in files:
        try:
            data = load(path.stem, decl, directory)
        except (ValueError, OSError) as err:
            print(f"  wz-node FAIL: {err}", file=sys.stderr)
            return 1
        out = generated_path(path.stem, directory)
        out.parent.mkdir(exist_ok=True)
        out.write_text(emit(path.stem, data, digest(path.stem, directory)), encoding="utf-8")
    print(f"wz-node: wrote {len(files)} generated file(s)")
    return 0


# ---------------------------------------------------------------------------
# The C header of a node (--emit-c)
# ---------------------------------------------------------------------------

# The keys of a pico config the endpoints are inserted under (zp_config_insert),
# crates/wz-capi-pico/src/config.rs: Z_CONFIG_MODE_KEY and the two after it.
C_MODE_KEY, C_CONNECT_KEY, C_LISTEN_KEY = 0x40, 0x41, 0x42

# The entities a C session declares, by the kind a declaration names them with: the word of the
# header's count and the limit of the session each is a row of.
C_ENTITY_LIMITS = {
    "publisher": ("PUBLISHERS", "MAX_PUBLISHERS"),
    "subscriber": ("SUBSCRIBERS", "MAX_SUBSCRIPTIONS"),
    "queryable": ("QUERYABLES", "MAX_QUERYABLES"),
    "querier": ("QUERIERS", "MAX_QUERIERS"),
    "liveliness-token": ("TOKENS", "MAX_LOCAL_TOKENS"),
}

# What a C session's config has no row for, by the word a declaration states it with. Each is
# refused and never dropped: a header that left one out would be a node that lost it.
C_REFUSED_ROLES = {
    "peer": "a C session's config dials a locator and holds no node by its zid",
    "commander": "a C session binds no lifecycle verb in band",
}
C_REFUSED_CONTROL = ("[node] control: a C program's standard input and output are its own, not a "
                     "channel of its session")
C_REFUSED_IDENTITY = ("identity: a C session is handed its key and certificate by the program, not "
                      "by files its config names")
C_REFUSED_ALLOW = "allow: a C session's closed key set carries no allowance of a peer"
C_REFUSED_TTL = "endpoint multicast: the group locator of a C session's config states no ttl"

# Where crates/wz-capi-pico holds the layout of zext_link_settings_t (zext/links.h), the same on every
# target, and the code of each width a link offers (ZEXT_SN_RESOLUTION_*).
LINK_SETTINGS_SOURCE = "crates/wz-capi-pico/src/link_settings.rs"
LINK_SN_RESOLUTION_CODES = {"bits-8": 1, "bits-16": 2, "bits-32": 3, "bits-64": 4}

# zext_config_plan_t of zext/memory.h: the violations it holds the words of, the bytes of a limit's
# id, and the alignment the pools' memory is handed on (zext_object_pool_place).
PLAN_VIOLATIONS = 10
PLAN_LIMIT_BYTES = 48
POOL_ALIGN = 16

# The record a library states its build's plan in (crates/wz-capi-pico/src/config_plan/record.rs):
# eight bytes of magic, then rows of eight words of eight bytes in the target's byte order, its head
# and its entries.
PLAN_RECORD_SECTION = ".wz_plan_record"
PLAN_RECORD_MAGIC = b"WZPLAN\0\0"
PLAN_RECORD_VERSION = 1
PLAN_RECORD_ENTRIES = 24
PLAN_RECORD_STACK_HOST = 0
PLAN_RECORD_HEAD_WORDS = ("version", "pointer", "pool_bytes", "pool_align", "sessions", "entries", "_6", "_7")
PLAN_RECORD_ENTRY_WORDS = ("stack", "dials", "listens", "udp_listens", "groups", "bytes", "align", "region_bytes")
PLAN_RECORD_ROW = len(PLAN_RECORD_ENTRY_WORDS)


class _PlanViolation(ctypes.Structure):
    """zext_limit_violation_t of zext/memory.h."""
    _fields_ = [("limit", ctypes.c_char * PLAN_LIMIT_BYTES), ("stated", ctypes.c_size_t),
                ("bound", ctypes.c_size_t)]


class _Plan(ctypes.Structure):
    """zext_config_plan_t of zext/memory.h."""
    _fields_ = [("struct_size", ctypes.c_size_t), ("session_bytes", ctypes.c_size_t),
                ("session_align", ctypes.c_size_t), ("region_bytes", ctypes.c_size_t),
                ("region_align", ctypes.c_size_t), ("object_pool_bytes", ctypes.c_size_t),
                ("violations", ctypes.c_size_t), ("violation", _PlanViolation * PLAN_VIOLATIONS)]


def c_document_limit(lim: dict) -> bool:
    """Whether a session's document may state `lim`: a limit of the session that no storage profile
    leaves to the build alone. Any other limit a node states is the build's to hold, which the
    header asserts at compile time instead."""
    return (wz_config.limit_scopes(lim)[0] == "session"
            and not {lim["binding_heap"], lim["binding_fixed"]} & {"build", "none"})


def c_session(data: dict, decl: dict) -> dict:
    """What the C ABI's session of a node is, from its validated declaration: the mode and the
    endpoints its config is given (zp_config_insert), the limits and policies its document states
    (zext_config_apply_document), what it declares with the limit each is held to, and its closed key
    set. Raises ValueError naming every word a C session's config has no row for."""
    endpoints = [ep for ep in data.get("endpoint", []) if isinstance(ep, dict)]
    problems = [f"endpoint {ep['role']}: {C_REFUSED_ROLES[ep['role']]}"
                for ep in endpoints if ep.get("role") in C_REFUSED_ROLES]
    dials = [ep for ep in endpoints if ep.get("role") == "dial"]
    listens = [ep for ep in endpoints if ep.get("role") == "listen"]
    groups = [ep for ep in endpoints if ep.get("role") == "multicast"]
    if any("ttl" in ep for ep in groups):
        problems.append(C_REFUSED_TTL)
    if "control" in data.get("node", {}):
        problems.append(C_REFUSED_CONTROL)
    if "identity" in data:
        problems.append(C_REFUSED_IDENTITY)
    if data.get("allow"):
        problems.append(C_REFUSED_ALLOW)
    by_id = {lim["id"]: lim for lim in decl["limits"]}
    stated = dict(data.get("limits", {}))
    rows = key_set_entities(data)
    counts = []
    for kind, (word, limit) in C_ENTITY_LIMITS.items():
        counts.append((word, sum(1 for row in rows if row["kind"] == kind), limit))
    counts.append(("PENDING_QUERIES", pending_need(data.get("entity", [])), "MAX_PENDING_QUERIES"))
    counts.append(("DIALS", len(dials), "MAX_STATIC_CONNECT"))
    counts.append(("ACCEPTS", sum(ep.get("accepts", 0) for ep in listens), "MAX_FACES"))
    counts.append(("GROUP_MEMBERS", sum(ep.get("members", 0) for ep in groups), "MAX_GROUP_MEMBERS"))
    for word, count, limit in counts:
        if limit in stated and count > stated[limit]:
            problems.append(f"limits: the node states {limit} {stated[limit]} and declares {count} "
                            f"{word.lower().replace('_', ' ')}")
    if problems:
        raise ValueError("; ".join(problems))
    # The listen key takes the node's port, else its group, as zenoh-pico's one listen locator; a
    # group beside a port is a row of the document's `zext/groups`, which the session joins beside
    # what the key opens (zext_config_group), with the members the declaration states of it.
    listen = (listens or groups or [None])[0]
    beside = groups if listens else []
    # What an endpoint states of its own link apart from the session's, handed for that endpoint
    # to zext_config_set_link_settings: the width it offers, and a group's keepalives in a lease.
    links = [{"endpoint": ep["locator"],
              "sn_resolution": None if ep.get("sn_resolution", "session") == "session" else ep["sn_resolution"],
              "keep_alive": ep.get("keep_alive")}
             for ep in dials + listens + groups
             if ep.get("sn_resolution", "session") != "session" or "keep_alive" in ep]
    policies = data.get("policy", {})
    return {
        "mode": "peer" if listen is not None else "client",
        "connect": [ep["locator"] for ep in dials],
        "listen": listen["locator"] if listen is not None else None,
        "groups": [{"endpoint": ep["locator"], "members": ep["members"]} for ep in beside],
        "links": links,
        "limits": {k: v for k, v in stated.items() if c_document_limit(by_id[k])},
        "policies": {pol["id"]: policies[pol["id"]] for pol in decl["policies"] if pol["id"] in policies},
        "counts": counts,
        "stated": sorted(stated.items()),
        "shape": (len(dials), len(listens),
                  sum(1 for ep in listens if ep["locator"].startswith("udp/")), len(groups)),
        "key_set": wz_key_set.build(rows) if states_closed_key_set(data) else None,
    }


def link_settings_layout() -> dict[str, int]:
    """Where each member of zext_link_settings_t lies, and its bytes under `size`, as the library's own
    build asserts them (LINK_SETTINGS_SOURCE)."""
    source = (ROOT / LINK_SETTINGS_SOURCE).read_text(encoding="utf-8")
    at = {member: int(offset) for member, offset in
          re.findall(r"offset_of!\(zext_link_settings_t, (\w+)\) == (\d+)\)", source)}
    size = re.findall(r"size_of::<zext_link_settings_t>\(\) == (\d+)\)", source)
    if len(size) != 1 or not {"sn_resolution", "group_keep_alive"} <= at.keys():
        raise ValueError(f"{LINK_SETTINGS_SOURCE} asserts no whole layout of zext_link_settings_t")
    return at | {"size": int(size[0])}


def link_settings(link: dict) -> ctypes.Array:
    """The zext_link_settings_t of a link of the node's C session, as the bytes the library reads: its
    size, the width the link offers and a group's keepalives where the endpoint states them, and
    every other member zero, which is the session's."""
    layout = link_settings_layout()
    raw = (ctypes.c_uint8 * layout["size"])()
    ctypes.c_size_t.from_buffer(raw, 0).value = layout["size"]
    if link["sn_resolution"] is not None:
        raw[layout["sn_resolution"]] = LINK_SN_RESOLUTION_CODES[link["sn_resolution"]]
    if link["keep_alive"] is not None:
        ctypes.c_uint32.from_buffer(raw, layout["group_keep_alive"]).value = link["keep_alive"]
    return raw


def c_link_settings(link: dict) -> str:
    """The C initializer of a link's zext_link_settings_t: what `link_settings` writes, by name."""
    members = [".struct_size = sizeof(zext_link_settings_t)"]
    if link["sn_resolution"] is not None:
        members.append(".sn_resolution = ZEXT_SN_RESOLUTION_" + link["sn_resolution"].upper().replace("-", "_"))
    if link["keep_alive"] is not None:
        members.append(f".group_keep_alive = {link['keep_alive']}u")
    return "{" + ", ".join(members) + "}"


def c_document(session: dict) -> str | None:
    """The zenoh JSON5 document of a C session (only its zext member is read), or None when the
    node states no limit, no policy and no group beside its port, so the program needs no reader of
    one."""
    if not session["limits"] and not session["policies"] and not session["groups"]:
        return None
    zext: dict = {"version": 1}
    if session["policies"]:
        zext["policies"] = session["policies"]
    if session["limits"]:
        zext["limits"] = session["limits"]
    if session["groups"]:
        zext["groups"] = session["groups"]
    return json.dumps({"zext": zext}, separators=(", ", ": "))


def plan_of_struct(plan: _Plan) -> dict:
    """A zext_config_plan_t as the header reads it: the violations it wrote and how many there are,
    the session's block with the region that holds it, and the pools."""
    written = plan.violation[:min(plan.violations, PLAN_VIOLATIONS)]
    return {
        "violations": [(v.limit.decode("utf-8", "replace"), v.stated, v.bound) for v in written],
        "violation_count": plan.violations,
        "session": {"bytes": plan.session_bytes, "region_bytes": plan.region_bytes,
                    "align": plan.region_align if plan.region_bytes else plan.session_align},
        "pools": {"bytes": plan.object_pool_bytes, "align": POOL_ALIGN},
    }


def held_plan(plan: dict) -> dict:
    """`plan` when it has no violation; a node the library would refuse gets no header."""
    if plan["violation_count"]:
        found = ", ".join(f"{limit} stated {stated} past {bound}" for limit, stated, bound in plan["violations"])
        rest = plan["violation_count"] - len(plan["violations"])
        raise ValueError(f"the library's plan of the node finds {plan['violation_count']} "
                         f"violation(s): {found}" + (f" and {rest} more" if rest > 0 else ""))
    return plan


# The frozen ABI baselines of the pico C ABI (scripts/lib/capi_abi_baseline_gate.py), one for
# each preset and target: the layout of every type the package's headers declare.
ABI_BASELINES = ROOT / "docs" / "abi" / "capi-pico"
OWNED_CONFIG_TYPES = ("struct <z_owned_config_t>", "struct z_owned_config_t")
# The targets of the baselines by a library's header: the machine of a little-endian 64-bit ELF
# (Linux) and of a PE (Windows).
ELF_TARGETS = {62: "x86_64-linux-gnu", 183: "aarch64-linux-gnu"}
PE_TARGETS = {0x8664: "x86_64-windows", 0x14C: "x86-windows"}


def library_target(blob: bytes) -> str:
    """The target a shared library was built for, as the ABI baselines name it, read from its
    header. A library of any other is refused: no baseline states its layout."""
    if blob[:4] == b"\x7fELF" and len(blob) >= 0x14 and blob[5] in (1, 2):
        (machine,) = struct.unpack_from("<H" if blob[5] == 1 else ">H", blob, 0x12)
        if blob[4] == 2 and blob[5] == 1 and machine in ELF_TARGETS:
            return ELF_TARGETS[machine]
        raise ValueError(f"an ELF library of machine {machine}, class {blob[4]} and byte order "
                         f"{blob[5]}, whose layout no ABI baseline states")
    if blob[:2] == b"MZ" and len(blob) >= 0x40:
        (at,) = struct.unpack_from("<I", blob, 0x3C)
        if blob[at:at + 4] == b"PE\0\0" and len(blob) >= at + 6:
            (machine,) = struct.unpack_from("<H", blob, at + 4)
            if machine in PE_TARGETS:
                return PE_TARGETS[machine]
            raise ValueError(f"a PE library of machine 0x{machine:x}, whose layout no ABI baseline states")
    raise ValueError("a library that is neither an ELF nor a PE file, whose layout no ABI baseline states")


def owned_config_bytes(target: str, baselines: pathlib.Path = ABI_BASELINES) -> int:
    """The bytes of z_owned_config_t on `target`, as every frozen ABI baseline of that target
    states them. None, or two that differ, is refused: the storage handed to the library is the
    ABI's, never a guess."""
    sizes = {}
    for path in sorted(baselines.glob(f"*--{target}.json")):
        types = json.loads(path.read_text(encoding="utf-8")).get("types", {})
        for key in OWNED_CONFIG_TYPES:
            found = re.search(r" size=(\d+) ", types.get(key, ""))
            if found:
                sizes[path.name] = int(found[1])
    if not sizes:
        raise ValueError(f"no ABI baseline of {target} states z_owned_config_t")
    if len(set(sizes.values())) != 1:
        raise ValueError(f"the ABI baselines of {target} state z_owned_config_t at different sizes: {sizes}")
    return next(iter(sizes.values()))


def library_plan(path: pathlib.Path, session: dict) -> dict:
    """The plan of the node's session by the library that will open it: loaded on this host, the
    config made as the program makes it and asked of zext_config_get_plan. A library this host cannot
    load is refused; it is read with --record, never planned by another build. The config is
    made in storage of the size the ABI baselines of the library's target state."""
    owned_bytes = owned_config_bytes(library_target(path.read_bytes()))
    word = ctypes.sizeof(ctypes.c_void_p)
    if owned_bytes % word:
        raise ValueError(f"z_owned_config_t is {owned_bytes} bytes, not whole words of this host's {word}")
    try:
        lib = ctypes.CDLL(str(path.resolve()))
    except OSError as err:
        raise ValueError(f"{path.name}: the library cannot be loaded on this host ({err}); a library "
                         f"built for another target is read with --record") from err
    try:
        default, loan, insert = lib.z_config_default, lib.z_config_loan_mut, lib.zp_config_insert
        door, move, drop = lib.zext_config_get_plan, lib.z_config_move, lib.z_config_drop
        document = lib.zext_config_apply_document if c_document(session) is not None else None
        settings = lib.zext_config_set_link_settings if session["links"] else None
    except AttributeError as err:
        raise ValueError(f"{path.name}: {err}: the plan is in a library with the config-plan "
                         f"capability, a document in one with config-document and a link's "
                         f"settings in one with link-settings") from err
    for fn, args, result in ((default, [ctypes.c_void_p], ctypes.c_int8),
                             (loan, [ctypes.c_void_p], ctypes.c_void_p),
                             (insert, [ctypes.c_void_p, ctypes.c_uint8, ctypes.c_char_p], ctypes.c_int8),
                             (door, [ctypes.c_void_p, ctypes.POINTER(_Plan)], ctypes.c_int8),
                             (move, [ctypes.c_void_p], ctypes.c_void_p),
                             (drop, [ctypes.c_void_p], None)):
        fn.argtypes, fn.restype = args, result
    if document is not None:
        document.argtypes, document.restype = [ctypes.c_void_p, ctypes.c_char_p], ctypes.c_int8
    if settings is not None:
        settings.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_void_p]
        settings.restype = ctypes.c_int8

    def held(what: str, code: int) -> None:
        if code != 0:
            raise ValueError(f"{path.name}: {what} answered {code}: the library refuses the node's config")

    owned = (ctypes.c_void_p * (owned_bytes // word))()
    held("z_config_default", default(ctypes.addressof(owned)))
    try:
        config = loan(ctypes.addressof(owned))
        held("zp_config_insert(Z_CONFIG_MODE_KEY)", insert(config, C_MODE_KEY, session["mode"].encode()))
        for locator in session["connect"]:
            held(f"zp_config_insert(Z_CONFIG_CONNECT_KEY, {locator})",
                 insert(config, C_CONNECT_KEY, locator.encode()))
        if session["listen"] is not None:
            held(f"zp_config_insert(Z_CONFIG_LISTEN_KEY, {session['listen']})",
                 insert(config, C_LISTEN_KEY, session["listen"].encode()))
        if document is not None:
            held("zext_config_apply_document", document(config, c_document(session).encode()))
        for link in session["links"]:
            # Held by a name until the call returns: the library reads the bytes during it.
            stated = link_settings(link)
            held(f"zext_config_set_link_settings({link['endpoint']})",
                 settings(config, link["endpoint"].encode(), ctypes.addressof(stated)))
        out = _Plan(struct_size=ctypes.sizeof(_Plan))
        held("zext_config_get_plan", door(config, ctypes.byref(out)))
    finally:
        drop(move(ctypes.addressof(owned)))
    return held_plan(plan_of_struct(out))


def elf_section(blob: bytes, name: str) -> tuple[bytes, str, int] | None:
    """The bytes of the section `name` of an ELF file, the struct byte order of its words and its
    pointer width in bytes, or None when it has no such section."""
    if blob[:4] != b"\x7fELF" or blob[4] not in (1, 2) or blob[5] not in (1, 2):
        raise ValueError("not an ELF file of a class and byte order this reader knows")
    order, wide = ("<" if blob[5] == 1 else ">"), blob[4] == 2
    try:
        if wide:
            (shoff,) = struct.unpack_from(order + "Q", blob, 0x28)
            shentsize, shnum, shstrndx = struct.unpack_from(order + "HHH", blob, 0x3A)
        else:
            (shoff,) = struct.unpack_from(order + "I", blob, 0x20)
            shentsize, shnum, shstrndx = struct.unpack_from(order + "HHH", blob, 0x2E)
        if shoff == 0:
            return None

        def header(index: int) -> tuple[int, ...]:
            # sh_name, sh_type, sh_flags, sh_addr, sh_offset, sh_size, sh_link
            return struct.unpack_from(order + ("IIQQQQI" if wide else "IIIIIII"), blob, shoff + index * shentsize)

        # More sections than a header's field holds are counted in the first section's header.
        if shnum == 0:
            shnum = header(0)[5]
        if shstrndx == 0xFFFF:
            shstrndx = header(0)[6]
        names = header(shstrndx)[4]
        for index in range(shnum):
            sh_name, sh_type, _, _, offset, size, _ = header(index)
            start = names + sh_name
            if blob[start:blob.index(b"\0", start)] != name.encode():
                continue
            if sh_type == 8 or offset + size > len(blob):
                raise ValueError(f"its section {name} holds no bytes of the file")
            return blob[offset:offset + size], order, 8 if wide else 4
    except (struct.error, ValueError) as err:
        raise ValueError(f"an ELF file this reader cannot read: {err}") from err
    return None


def archive_members(blob: bytes) -> list[tuple[str, bytes]]:
    """The members of an ar archive (`!<arch>`, GNU or BSD names), its symbol tables left out."""
    members, at, long_names = [], 8, b""
    while at + 60 <= len(blob):
        head = blob[at:at + 60]
        if head[58:60] != b"\x60\n":
            raise ValueError("an archive whose member header is no ar header")
        raw = head[:16].decode("ascii", "replace").rstrip()
        size = int(head[48:58].decode("ascii", "replace").strip() or "0")
        body = blob[at + 60:at + 60 + size]
        at += 60 + size + (size & 1)
        if raw == "//":
            long_names = body
        elif raw in ("/", "/SYM64/", "__.SYMDEF", "__.SYMDEF SORTED"):
            continue
        elif raw.startswith("#1/"):
            length = int(raw[3:])
            members.append((body[:length].rstrip(b"\0").decode("utf-8", "replace"), body[length:]))
        elif raw[:1] == "/" and raw[1:].isdigit():
            start = int(raw[1:])
            members.append((long_names[start:long_names.find(b"/\n", start)].decode("utf-8", "replace"), body))
        else:
            members.append((raw.rstrip("/"), body))
    return members


def decode_plan_record(section: bytes, order: str, pointer_bytes: int) -> dict:
    """A plan record as record.rs writes it, checked before a word is read: its magic, its version
    and the pointer width it states against the file's."""
    if section[:8] != PLAN_RECORD_MAGIC:
        raise ValueError(f"its {PLAN_RECORD_SECTION} does not start with the record's magic")
    if len(section) < len(PLAN_RECORD_MAGIC) + (1 + PLAN_RECORD_ENTRIES) * PLAN_RECORD_ROW * 8:
        raise ValueError(f"its {PLAN_RECORD_SECTION} is {len(section)} bytes, shorter than a record")

    def row(index: int) -> tuple[int, ...]:
        return struct.unpack_from(order + f"{PLAN_RECORD_ROW}Q", section,
                                  len(PLAN_RECORD_MAGIC) + index * PLAN_RECORD_ROW * 8)

    head = dict(zip(PLAN_RECORD_HEAD_WORDS, row(0)))
    if head["version"] != PLAN_RECORD_VERSION:
        raise ValueError(f"its record is of version {head['version']}; this reader reads {PLAN_RECORD_VERSION}")
    if head["pointer"] != pointer_bytes:
        raise ValueError(f"its record states pointers of {head['pointer']} bytes in a file of {pointer_bytes}")
    if head["entries"] > PLAN_RECORD_ENTRIES:
        raise ValueError(f"its record states {head['entries']} entries, past the {PLAN_RECORD_ENTRIES} it holds")
    return {
        "pools": {"bytes": head["pool_bytes"], "align": head["pool_align"]},
        "entries": [dict(zip(PLAN_RECORD_ENTRY_WORDS, row(index)))
                    for index in range(1, 1 + head["entries"])],
    }


def file_plan_record(blob: bytes) -> dict:
    """The plan record of a library archive or a linked ELF image: the one record its objects
    carry. None, or two that differ, is refused."""
    if blob.startswith(b"!<thin>\n"):
        raise ValueError("a thin archive holds no member's bytes: give the archive of its objects, or "
                         "the linked image")
    if blob.startswith(b"!<arch>\n"):
        members = [(name, body) for name, body in archive_members(blob) if body[:4] == b"\x7fELF"]
    elif blob[:4] == b"\x7fELF":
        members = [("", blob)]
    else:
        raise ValueError("neither an ELF file nor an ar archive")
    records = []
    for name, body in members:
        try:
            found = elf_section(body, PLAN_RECORD_SECTION)
            if found is not None:
                records.append(decode_plan_record(*found))
        except ValueError as err:
            raise ValueError(f"{name or 'the image'}: {err}") from err
    if not records:
        raise ValueError(f"no {PLAN_RECORD_SECTION}: a library without the config-plan capability, or of "
                         f"a target whose objects are not ELF")
    if any(record != records[0] for record in records[1:]):
        raise ValueError(f"its objects carry {len(records)} plan records that differ")
    return records[0]


def record_plan(record: dict, session: dict) -> dict:
    """The plan of the node's session as the build's record states it: the build's pools, and the
    block of the first region over the host's links that admits the session (it dials at most the
    region's endpoints, some where the region's dial some, and listens on and joins as many). A
    session no region admits is laid out from its config at the open, which only the loaded library
    plans."""
    dials, listens, udp_listens, groups = session["shape"]
    for entry in record["entries"]:
        if (entry["stack"] == PLAN_RECORD_STACK_HOST and entry["bytes"]
                and entry["dials"] >= dials and bool(entry["dials"]) == bool(dials)
                and (entry["listens"], entry["udp_listens"], entry["groups"]) == (listens, udp_listens, groups)):
            return {"violations": [], "violation_count": 0, "pools": record["pools"],
                    "session": {name: entry[name] for name in ("bytes", "align", "region_bytes")}}
    raise ValueError(f"the record has no region over the host's links for a session that dials "
                     f"{dials}, listens on {listens} ({udp_listens} of them udp) and joins {groups}: the "
                     f"build lays out none, and an open of such a session is planned by the loaded "
                     f"library (--library)")


def c_string(text: str) -> str:
    """A C string literal of `text`'s UTF-8 bytes: printable ASCII as it is, every other byte, a
    quote, a backslash and a question mark (which could start a trigraph) in octal."""
    return '"' + "".join(chr(b) if 0x20 <= b < 0x7F and chr(b) not in '"\\?' else f"\\{b:03o}"
                         for b in text.encode("utf-8")) + '"'


def c_array(head: str, items: list[str], indent: str = "    ", width: int = 100) -> list[str]:
    """`head = { items };` packed into lines of at most `width` characters."""
    lines, line = [head + " = {"], indent
    for item in items:
        if len(line) + len(item) + 2 > width and line.strip():
            lines.append(line.rstrip())
            line = indent
        line += item + ", "
    if line.strip():
        lines.append(line.rstrip())
    return lines + ["};"]


def c_key_set_lines(table: dict, low: str) -> list[str]:
    """The closed key set as zext_config_set_key_set reads it (zext_key_set_t): the arrays a program
    lends it, static and constant, and the struct that names them."""
    text = "".join(table["keys"])
    arrays = (("ends", table["ends"]), ("offsets", table["offsets"]), ("members", table["members"]))
    for what, values in arrays:
        if any(value > 0xFFFFFFFF for value in values):
            raise ValueError(f"key set: its {what} pass the 32 bits zext_key_set_t holds")
    if len(table["keys"]) > 0xFFFFFFFF:
        raise ValueError("key set: its keys pass the 32 bits zext_key_set_t holds")
    lines = [f"static const char {low}_key_text[] ="]
    chunk = 64
    pieces = [text[at:at + chunk] for at in range(0, len(text), chunk)] or [""]
    lines += [f"    {c_string(piece)}" for piece in pieces]
    lines[-1] += ";"
    names = {}
    for what, values in arrays:
        names[what] = f"{low}_key_{what}" if values else "NULL"
        if values:
            lines += c_array(f"static const uint32_t {low}_key_{what}[{len(values)}]", [str(v) for v in values])
    entities = [f"{{.key = {key_id}u, .kind = ZEXT_ENTITY_{kind.upper().replace('-', '_')}}}"
                for kind, key_id, _ in table["entities"]]
    names["entities"] = f"{low}_key_entities" if entities else "NULL"
    if entities:
        lines += c_array(f"static const zext_key_set_entity_t {low}_key_entities[{len(entities)}]", entities)
    lines += [
        f"static const zext_key_set_t {low}_key_set = {{",
        "    sizeof(zext_key_set_t),",
        f"    {low}_key_text, {len(text.encode('utf-8'))},",
        f"    {names['ends']}, {len(table['ends'])},",
        f"    {names['offsets']}, {len(table['offsets'])},",
        f"    {names['members']}, {len(table['members'])},",
        f"    {names['entities']}, {len(entities)},",
        "};",
    ]
    return lines


def emit_c(name: str, session: dict, plan: dict, declaration_sha256: str, source: tuple[str, str, str]) -> str:
    """The C header of a node's session: its config, what it declares held to the build's
    ZEXT_LIMIT_<ID> in config.h, the memory its plan asks with static storage for it, and its closed
    key set. `source` is how the plan was read (`library` or `record`), the file's name and its
    SHA-256. Under a record, a limit the document states is asserted equal to the build's: the
    record's regions admit a session laid out under the build's limits only."""
    how, file_name, file_sha256 = source
    ident = re.sub(r"[^A-Za-z0-9]", "_", name)
    up, low = f"WZ_NODE_{ident.upper()}", f"wz_node_{ident.lower()}"
    lines = [
        f"/* The C session of the node {name}, generated by scripts/lib/wz_node.py --emit-c: do not edit.",
        f" * declaration sha256 {declaration_sha256}",
        f" * plan read from the {'library' if how == 'library' else 'plan record of'} {file_name}, "
        f"sha256 {file_sha256}",
        " *",
        " * Its assertions hold the node to the config.h of the build the plan was read from",
        " * (ZEXT_LIMIT_<ID>): a program compiled against another build's headers does not compile.",
        f" * Define {up}_DEFINE in the one translation unit that holds the node's storage and tables. */",
        f"#ifndef {up}_H",
        f"#define {up}_H",
        "",
        "#include <stddef.h>",
        "#include <stdint.h>",
        "",
        "#include <zenoh-pico.h>",
        "",
        '#include "zext.h"',
        "",
        "/* The config: MODE under Z_CONFIG_MODE_KEY, each CONNECT_<n> under Z_CONFIG_CONNECT_KEY and",
        " * LISTEN under Z_CONFIG_LISTEN_KEY (zp_config_insert), and DOCUMENT handed to",
        " * zext_config_apply_document. */",
        f"#define {up}_MODE {c_string(session['mode'])}",
        f"#define {up}_CONNECT_COUNT {len(session['connect'])}",
    ]
    lines += [f"#define {up}_CONNECT_{index} {c_string(loc)}" for index, loc in enumerate(session["connect"])]
    if session["listen"] is not None:
        lines.append(f"#define {up}_LISTEN {c_string(session['listen'])}")
    document = c_document(session)
    if document is not None:
        lines.append(f"#define {up}_DOCUMENT {c_string(document)}")
    if session["links"]:
        lines += [
            "",
            "/* What a link is opened with apart from the session's: the n-th of LINK_SETTINGS handed",
            " * with the n-th of LINK_ENDPOINTS to zext_config_set_link_settings, after the document. */",
            f"#define {up}_LINK_COUNT {len(session['links'])}",
            f"#define {up}_LINK_ENDPOINTS {{{', '.join(c_string(link['endpoint']) for link in session['links'])}}}",
            f"#define {up}_LINK_SETTINGS {{{', '.join(c_link_settings(link) for link in session['links'])}}}",
        ]
    lines += ["", "/* What the node declares, each held to the limit of the build it is a row of. */"]
    for word, count, limit in session["counts"]:
        lines.append(f"#define {up}_{word} {count}")
    for word, count, limit in session["counts"]:
        lines.append(f"_Static_assert({up}_{word} <= ZEXT_LIMIT_{limit}, "
                     f"{c_string(f'the build holds fewer {limit} than the node declares')});")
    if session["stated"]:
        lines += ["", "/* The limits the node states. */"]
    for limit, value in session["stated"]:
        if how == "record" and limit in session["limits"]:
            lines.append(f"_Static_assert({value} == ZEXT_LIMIT_{limit}, "
                         f"{c_string(f'the record plans a session under the build value of {limit} only')});")
        else:
            lines.append(f"_Static_assert({value} <= ZEXT_LIMIT_{limit}, "
                         f"{c_string(f'the node states {limit} past the build')});")
    held, pools = plan["session"], plan["pools"]
    lines += ["", "/* The memory the node's session asks: the block an open takes, the alignment it is handed on",
              " * and, where the library takes a region (zext_config_set_session_region), the bytes of one that",
              " * holds it; and what the pools of the library's objects take as its first object reserves",
              " * them. A program that places them itself asks zext_object_pool_storage_size, which counts what",
              " * a build keeps after them. */",
              f"#define {up}_SESSION_BYTES {held['bytes']}",
              f"#define {up}_SESSION_ALIGN {held['align']}",
              f"#define {up}_OBJECT_POOL_BYTES {pools['bytes']}",
              f"#define {up}_OBJECT_POOL_ALIGN {pools['align']}"]
    storage: list[str] = []
    if held["region_bytes"]:
        lines.append(f"#define {up}_SESSION_REGION_BYTES {held['region_bytes']}")
        storage.append(f"static _Alignas({up}_SESSION_ALIGN) unsigned char "
                       f"{low}_session_region[{up}_SESSION_REGION_BYTES];")
    if session["key_set"] is not None:
        lines += ["", "#if !defined(ZEXT_FEATURE_KEY_SET_CLOSED) || ZEXT_FEATURE_KEY_SET_CLOSED != 1",
                  '#error "the node states a closed key set: its library is built with the key-set-closed capability"',
                  "#endif"]
    tables = c_key_set_lines(session["key_set"], low) if session["key_set"] is not None else []
    if storage or tables:
        lines += ["", f"#if defined({up}_DEFINE)", *storage, *tables, f"#endif /* {up}_DEFINE */"]
    lines += ["", f"#endif /* {up}_H */", ""]
    return "\n".join(lines)


def declared(argument: str, decl: dict) -> tuple[str, dict, str]:
    """A node by its registered id, or a declaration given as a file (`<id>.toml`), validated as
    the C session of the node: its name, what it says and the SHA-256 of its bytes."""
    if argument.endswith(".toml"):
        name, data, blob = read_file(pathlib.Path(argument), decl, image=False)
        return name, data, hashlib.sha256(blob).hexdigest()
    return argument, load(argument, decl, image=False), digest(argument)


# ---------------------------------------------------------------------------
# Selftest
# ---------------------------------------------------------------------------

SAMPLE = """schema = 1

[node]
id = "n"
help = "A node."
target = "slot"

[[endpoint]]
role = "dial"
locator = "tcp/10.0.0.1:7447"

[[entity]]
kind = "queryable"
key = "lab/doc/a"
document_bytes = 512

[limits]
MAX_QUERYABLES = 2
"""


def _selftest() -> int:
    decl = wz_config.load_decl()

    def expect(what: str, ok: bool) -> None:
        if not ok:
            raise AssertionError(what)

    def problems(text: str, name: str = "n") -> list[str]:
        return validate(name, wz_config.read_decl_toml(text), decl)

    def refuses(what: str, text: str, needle: str, name: str = "n") -> None:
        found = problems(text, name)
        expect(f"{what}: expected a finding naming {needle!r}, got {found}", any(needle in p for p in found))

    expect("the sample is a valid node", problems(SAMPLE) == [])
    # The generator's key is the one `lifecycle_wire::VerbWords` writes: both are held to one file.
    vectors = (ROOT / "scripts/lib/verb_key_vectors.txt").read_text(encoding="utf-8").splitlines()
    held = 0
    for line in vectors:
        if not line or line.startswith("#"):
            continue
        verb, of, about, whatami, generation, mode, key = line.split(" ")
        ent = {"kind": "querier", "verb": verb, "of": of, "about": about, "whatami": whatami,
               "mode": mode}
        if generation != "-":
            ent["generation"] = int(generation)
        expect(f"the generator makes {key} from {line!r}", verb_key(ent, about) == key)
        held += 1
    expect("the key vectors were read", held >= 7)
    data = wz_config.read_decl_toml(SAMPLE)
    sha = "0" * 64
    rs = emit("n", data, sha)
    expect("the endpoint is the generated router",
           'pub const DIALED: [&str; 1] = ["tcp/10.0.0.1:7447"];' in rs and "pub const DIALS: usize = 1;" in rs)
    expect("the declaration's digest is a constant of the generated file",
           f'pub const DECLARATION_SHA256: &str = "{sha}";' in rs)
    expect("a tcp endpoint is not tls", "pub const TLS: bool = false;" in rs)
    expect("the documents are the queryables", 'pub const DOCUMENTS: [(&str, usize); 1] = [("lab/doc/a", 512)];' in rs)
    expect("a tls endpoint sets the flag", "pub const TLS: bool = true;" in emit(
        "n", wz_config.read_decl_toml(SAMPLE.replace("tcp/", "tls/")), sha))
    expect("the file names its source and says it is generated",
           "GENERATED from the node declaration n.toml" in rs and "deploy/nodes" not in rs)
    expect("the budgets become the limit environment",
           env_lines(data, decl) == ["WZ_LIMIT_MAX_QUERYABLES=2"])
    expect("a node with no subscription declares none and holds cells of one byte nowhere",
           "pub const SUBSCRIBERS: usize = 0;" in rs and "pub const MIRRORS: usize = 0;" in rs
           and "pub const SAMPLE_MAX: usize = 1;" in rs)

    # A subscription keeps what it receives; a queryable may answer from one.
    sub = '\n[[entity]]\nkind = "subscriber"\nkey = "lab/in/a"\nsample_bytes = 64\n'
    mirror = '\n[[entity]]\nkind = "queryable"\nkey = "lab/in/a"\nfrom = "lab/in/a"\n'
    expect("a subscription is a valid entity", problems(SAMPLE + sub) == [])
    expect("a queryable that answers from it is valid, under the key it subscribes to",
           problems(SAMPLE + sub + mirror) == [])
    both = emit("n", wz_config.read_decl_toml(SAMPLE + sub + mirror), sha)
    expect("the subscription and its size are generated",
           'pub const SUBSCRIPTIONS: [(&str, usize); 1] = [("lab/in/a", 64)];' in both
           and "pub const SUBSCRIBERS: usize = 1;" in both and "pub const SAMPLE_MAX: usize = 64;" in both)
    expect("the mirror names the subscription it answers from, by place",
           'pub const MIRRORED: [(&str, usize); 1] = [("lab/in/a", 0)];' in both
           and "pub const MIRRORS: usize = 1;" in both)
    expect("the mirror is not a document",
           'pub const DOCUMENTS: [(&str, usize); 1] = [("lab/doc/a", 512)];' in both)
    expect("every cell is as large as the largest subscription",
           "pub const SAMPLE_MAX: usize = 100;" in emit("n", wz_config.read_decl_toml(
               SAMPLE + sub + '\n[[entity]]\nkind = "subscriber"\nkey = "lab/in/b"\nsample_bytes = 100\n'), sha))
    two = wz_config.read_decl_toml(SAMPLE + sub + '\n[[entity]]\nkind = "subscriber"\nkey = "lab/in/b"\n'
                                   'sample_bytes = 8\n' + '\n[[entity]]\nkind = "queryable"\nkey = "lab/in/b"\n'
                                   'from = "lab/in/b"\n')
    expect("a mirror points at the place of its own subscription, not the first",
           'pub const MIRRORED: [(&str, usize); 1] = [("lab/in/b", 1)];' in emit("n", two, sha))
    expect("the budgets a subscription decides follow from it when the declaration states none",
           budgets(wz_config.read_decl_toml(SAMPLE + sub), decl)["MAX_SUBSCRIPTIONS"] >= 1)
    many = SAMPLE.replace("MAX_QUERYABLES = 2", "") + "".join(
        f'\n[[entity]]\nkind = "queryable"\nkey = "lab/q/{i}"\ndocument_bytes = 1\n' for i in range(4))
    expect("the queryables of a node decide MAX_QUERYABLES where the image's is too small",
           budgets(wz_config.read_decl_toml(many), decl)["MAX_QUERYABLES"] == 5)
    expect("and the registry holds what they need", problems(many) == [])

    refuses("a file named otherwise than its id", SAMPLE, "the file is named", "other")
    refuses("an unknown target", SAMPLE.replace('"slot"', '"heap"'), "target is 'heap'")
    # A listening endpoint: the port a node takes connections on and how many sessions of them it holds.
    listening = SAMPLE.replace(
        "[[entity]]", '[[endpoint]]\nrole = "listen"\nlocator = "tcp/0.0.0.0:17475"\naccepts = 2\n\n[[entity]]', 1)
    expect("a node that dials a router and listens is valid", problems(listening) == [])
    lrs = emit("n", wz_config.read_decl_toml(listening), sha)
    expect("the listener is a constant of the generated file",
           'pub const LISTENS: bool = true;' in lrs and 'pub const LISTEN: &str = "tcp/0.0.0.0:17475";' in lrs
           and "pub const LISTEN_ADDR: core::net::IpAddr =\n"
               "    core::net::IpAddr::V4(core::net::Ipv4Addr::new(0, 0, 0, 0));" in lrs
           and "pub const LISTEN_PORT: u16 = 17475;" in lrs
           and "pub const ACCEPTS: usize = 2;" in lrs)
    expect("its sessions are the dialled one and the accepted ones",
           'pub const DIALED: [&str; 1] = ["tcp/10.0.0.1:7447"];' in lrs and "pub const SESSIONS: usize = DIALS + PEERS + ACCEPTS;" in lrs)
    expect("a node that listens on nothing accepts nothing",
           "pub const LISTENS: bool = false;" in rs and "pub const ACCEPTS: usize = 0;" in rs
           and 'pub const LISTEN: &str = "";' in rs and "LISTEN_ADDR" not in rs and "LISTEN_PORT" not in rs)
    expect("a listener is a feature of the build, and the others are unchanged",
           features_of(wz_config.read_decl_toml(listening)) == ["declared", "listen"]
           and features_of(data) == ["declared"])
    listen_only = listening.replace('[[endpoint]]\nrole = "dial"\nlocator = "tcp/10.0.0.1:7447"\n\n', "")
    expect("a node that only listens is valid, and dials nothing",
           problems(listen_only) == [] and 'pub const DIALED: [&str; 0] = [];' in emit(
               "n", wz_config.read_decl_toml(listen_only), sha))
    expect("a tls endpoint it dials is not the listener's scheme",
           features_of(wz_config.read_decl_toml(listening.replace("tcp/10.0.0.1", "tls/10.0.0.1"))) ==
           ["declared", "tls", "listen"])
    refuses("a listener with no accepts", listening.replace("accepts = 2\n", ""), "accepts is None")
    refuses("a listener that accepts none", listening.replace("accepts = 2", "accepts = 0"), "accepts is 0")
    refuses("a listener that accepts more than the node holds",
            listening.replace("accepts = 2", "accepts = 5"), "from 1 to 4")
    refuses("accepts on a dialled endpoint", SAMPLE.replace('role = "dial"', 'role = "dial"\naccepts = 1'),
            "only a `listen` endpoint has `accepts`")
    refuses("a second listener", listening + '\n[[endpoint]]\nrole = "listen"\nlocator = "tcp/0.0.0.0:17476"\n'
            "accepts = 1\n", "more than 1 `listen`")
    refuses("a datagram listener is refused with the target's reason",
            listening.replace("tcp/0.0.0.0", "udp/0.0.0.0"), "a `udp` listener is not built on slot")
    # A secure listener: the channel's server side, which proves the zid of a node that opens a
    # session to this one.
    secure_listen = listening.replace("tcp/0.0.0.0", "tls/0.0.0.0")
    slrs = emit("n", wz_config.read_decl_toml(secure_listen), sha)
    expect("a secure listener is valid, built with the channel and its server side",
           problems(secure_listen) == []
           and features_of(wz_config.read_decl_toml(secure_listen)) == ["declared", "tls", "listen", "listen-tls"])
    expect("a secure listener makes the node secure and sizes the channel for every session it takes",
           "pub const TLS: bool = true;" in slrs and "pub const LISTEN_TLS: bool = true;" in slrs
           and "pub const SECURE_SESSIONS: usize = 2;" in slrs)
    expect("a plain listener is not the secure one, and a node with no channel sizes none",
           "pub const LISTEN_TLS: bool = false;" in lrs and "SECURE_SESSIONS" not in lrs)
    both_secure = secure_listen.replace("tcp/10.0.0.1", "tls/10.0.0.1")
    expect("the channel holds the router it dials and the sessions it takes",
           "pub const SECURE_SESSIONS: usize = 3;" in emit("n", wz_config.read_decl_toml(both_secure), sha))
    # A multicast group: a member of it publishes and subscribes, and the rest is refused by name.
    group_node = """schema = 1

[node]
id = "n"
help = "A node."
target = "slot"

[[endpoint]]
role = "multicast"
locator = "udp/224.0.0.224:7447"
members = 4

[[entity]]
kind = "subscriber"
key = "lab/in"
sample_bytes = 64

[[entity]]
kind = "publisher"
key = "lab/out"
period_ms = 200
document_bytes = 8
"""
    expect("a node that is a member of a group, publishes and subscribes is valid", problems(group_node) == [])
    grs = emit("n", wz_config.read_decl_toml(group_node), sha)
    expect("the group is a set of constants of the generated file",
           "pub const GROUPS: usize = 1;" in grs and 'pub const GROUP: &str = "udp/224.0.0.224:7447";' in grs
           and "pub const GROUP_ADDR: core::net::IpAddr =\n"
               "    core::net::IpAddr::V4(core::net::Ipv4Addr::new(224, 0, 0, 224));" in grs
           and "pub const GROUP_PORT: u16 = 7447;" in grs
           and "pub const GROUP_TTL: Option<u8> = None;" in grs and "pub const MEMBERS: usize = 4;" in grs
           and "pub const DIALS: usize = 0;" in grs and "pub const SESSIONS: usize = DIALS + PEERS + ACCEPTS;" in grs)
    expect("a node with no group is a member of none, and none of a group's constants is generated",
           "pub const GROUPS: usize = 0;" in rs and "MEMBERS" not in rs and "GROUP_TTL" not in rs
           and "GROUP_ADDR" not in rs)
    expect("a group is a feature of the build",
           features_of(wz_config.read_decl_toml(group_node)) == ["declared", "multicast"])
    grouped_view = view_of("n", wz_config.read_decl_toml(group_node), sha, pathlib.Path("n.rs"), decl)
    expect("a member of a group requires entropy and the group's socket, and may list the interfaces",
           grouped_view["requires"] == ["entropy", "multicast", "sockets-udp"]
           and grouped_view["may_require"] == ["interface-list"])
    expect("a group's publisher puts at a rate and under any arrival process",
           problems(group_node.replace("period_ms = 200", 'rate_per_s = "20"\narrivals = "poisson"\n'
                                       "arrival_seed = 1")) == [])
    refuses("a body made for each put on a node with a group",
            group_node.replace("document_bytes = 8", "payload_bytes = 8"),
            "`payload_bytes` is not carried by the group")
    refuses("a replay on a node with a group",
            group_node + '\n[[entity]]\nkind = "replay"\nkey = "lab/r"\n'
            '\n[[sample]]\nreplay = "lab/r"\ntext = "a"\n', "a `replay` is not carried by the group")

    # A replay: its samples in the driver's words, each naming the replay by its key.
    replay = ('\n[[entity]]\nkind = "replay"\nkey = "lab/r"\ntiming = "capture"\nspeed = "2.5"\n'
              '\n[[sample]]\nreplay = "lab/r"\ntext = "ab"\ncaptured_at_ms = 1000\n'
              '\n[[sample]]\nreplay = "lab/r"\nkey = "lab/r/other"\nhex = "00ff"\nmutation = "flip_bit"\n'
              'at_bit = 9\n'
              '\n[[sample]]\nreplay = "lab/r"\ntext = "xyz"\nmutation = "extend"\ncount = 2\nseed = 5\n')
    expect("a replay and its samples are valid", problems(SAMPLE + replay) == [])
    rrs = emit("n", wz_config.read_decl_toml(SAMPLE + replay), sha)
    expect("the replay is a row of its schedule and a range of the samples",
           'pub const REPLAYED: [(&str, wz_session_mcu::slot_replay::Timing, u64, &str, u64, usize, usize); 1] = '
           '[("lab/r", wz_session_mcu::slot_replay::Timing::Capture, 100, "2.5", 10000, 0, 3)];' in rrs)
    expect("each sample is its key, its bytes, its time and its mutation",
           '("lab/r", &[97, 98], Some(1000), wz_session_mcu::slot_replay::Mutation::None)' in rrs
           and '("lab/r/other", &[0, 255], None, wz_session_mcu::slot_replay::Mutation::FlipBit { at: 9 })' in rrs
           and 'Mutation::Extend { count: 2, seed: 5 })' in rrs)
    expect("a node with no replay declares none",
           "pub const REPLAYS: usize = 0;" in rs and "REPLAY_SAMPLES: [(&str, &[u8], Option<u64>, "
           "wz_session_mcu::slot_replay::Mutation); 0] = [];" in rs)
    refuses("a replay with no sample", SAMPLE + '\n[[entity]]\nkind = "replay"\nkey = "lab/r"\n', "has no sample")
    refuses("a sample of no replay", SAMPLE + '\n[[sample]]\nreplay = "lab/r"\ntext = "a"\n',
            "not the key of a replay")
    refuses("a sample with text and hex", SAMPLE + replay + '\n[[sample]]\nreplay = "lab/r"\ntext = "a"\nhex = "00"\n',
            "not both")
    refuses("a sample put on a pattern", SAMPLE + replay.replace("lab/r/other", "lab/r/*"), "is a pattern")
    refuses("a sample mutated past what a put carries",
            SAMPLE + replay.replace("count = 2", "count = 1024"), "mutated, its bytes are 1027")
    refuses("a seed of a flipped bit", SAMPLE + replay.replace("at_bit = 9", "at_bit = 9\nseed = 1"),
            "`seed` is read only when `mutation` is one of 'extend', 'scramble'")
    refuses("a speed that is not a decimal", SAMPLE + replay.replace('"2.5"', '"fast"'), "speed is 'fast'")
    refuses("more replays than the task cell keeps", SAMPLE + "".join(
        f'\n[[entity]]\nkind = "replay"\nkey = "lab/r{i}"\n\n[[sample]]\nreplay = "lab/r{i}"\ntext = "a"\n'
        for i in range(3)), "3 replays")
    expect("a closed key set sees a replay's sample keys as publishers",
           key_set_entities(wz_config.read_decl_toml(SAMPLE + replay))[-2:]
           == [{"kind": "publisher", "key": "lab/r"}, {"kind": "publisher", "key": "lab/r/other"}])
    expect("a ttl the declaration states is the one generated",
           "pub const GROUP_TTL: Option<u8> = Some(8);" in emit(
               "n", wz_config.read_decl_toml(group_node.replace("members = 4", "members = 4\nttl = 8")), sha))
    both = group_node.replace("[[entity]]", '[[endpoint]]\nrole = "dial"\nlocator = "tcp/10.0.0.1:7447"\n\n[[entity]]', 1)
    expect("a node may dial a router and be a member of a group", problems(both) == []
           and features_of(wz_config.read_decl_toml(both)) == ["declared", "multicast"])
    refuses("a group with no members", group_node.replace("members = 4\n", ""), "members is None")
    refuses("a group of more members than the node tracks", group_node.replace("members = 4", "members = 9"), "from 1 to 8")
    refuses("a hop limit of zero", group_node.replace("members = 4", "members = 4\nttl = 0"), "ttl is 0")
    refuses("a hop limit past a byte", group_node.replace("members = 4", "members = 4\nttl = 256"), "ttl is 256")
    refuses("a group that is not a multicast address", group_node.replace("224.0.0.224", "10.0.0.1"), "is not a group")
    # The same group and listener over IPv6: the address is written in brackets, as zenoh writes it,
    # and the constant is the address's 128 bits.
    group_v6 = group_node.replace("udp/224.0.0.224:7447", "udp/[ff02::7a]:7447")
    expect("an IPv6 group is valid", problems(group_v6) == [])
    expect("an IPv6 group is the address's bits",
           "pub const GROUP_ADDR: core::net::IpAddr =\n"
           "    core::net::IpAddr::V6(core::net::Ipv6Addr::from_bits("
           "0xff02000000000000000000000000007a));"
           in emit("n", wz_config.read_decl_toml(group_v6), sha))
    refuses("an IPv6 unicast address as a group", group_v6.replace("ff02::7a", "fd00::1"), "is not a group")
    refuses("brackets that hold no IPv6 address", group_v6.replace("ff02::7a", "ff02::7a::1"),
            "no IPv6 address in its brackets")
    refuses("an IPv6 address out of its brackets", group_v6.replace("[ff02::7a]", "ff02::7a"), "is not <scheme>")
    refuses("an octet with a leading zero", SAMPLE.replace("10.0.0.1", "10.0.0.01"), "leading zero")
    listening_v6 = listening.replace("tcp/0.0.0.0:17475", "tcp/[::]:17475")
    expect("an IPv6 listener is valid", problems(listening_v6) == [])
    expect("an IPv6 listener's address is the unspecified IPv6 address",
           "pub const LISTEN_ADDR: core::net::IpAddr =\n"
           "    core::net::IpAddr::V6(core::net::Ipv6Addr::from_bits("
           "0x00000000000000000000000000000000));"
           in emit("n", wz_config.read_decl_toml(listening_v6), sha))
    refuses("a group over TCP", group_node.replace("udp/", "tcp/"), "a group is `udp`, not `tcp`")
    refuses("members on a dialled endpoint", SAMPLE.replace('role = "dial"', 'role = "dial"\nmembers = 2'),
            "only a `multicast` endpoint has `members`")
    refuses("a second group", group_node + '\n[[endpoint]]\nrole = "multicast"\nlocator = "udp/224.0.0.225:7447"\n'
            "members = 2\n", "more than 1 `multicast`")
    for kind, extra in (("queryable", 'document_bytes = 16'),
                        ("querier", 'period_ms = 100\ntimeout_ms = 500\nreply_bytes = 16'),
                        ("liveliness-token", "")):
        refuses(f"a {kind} on a node that is a member of a group",
                group_node + f'\n[[entity]]\nkind = "{kind}"\nkey = "lab/x"\n{extra}\n',
                f"a `{kind}` is not carried by the group")
    refuses("a role outside the vocabulary", SAMPLE.replace('role = "dial"', 'role = "dail"'), "not one of dial")
    # A kind a target does not build is refused with the target's own words, or with a default when it
    # states none. The slot target builds every kind now, so the branch is driven on a target that
    # does not, for the length of the call.
    built = TARGETS["slot"]["entity_kinds"]
    TARGETS["slot"]["entity_kinds"] = built - {"publisher"}
    try:
        refuses("a kind the target does not build is refused, never dropped",
                SAMPLE + '\n[[entity]]\nkind = "publisher"\nkey = "p"\nperiod_ms = 1\ndocument_bytes = 1\n',
                "not built on slot: the target has no behaviour for it yet")
        TARGETS["slot"]["refused"]["publisher"] = "the target has no clock"
        refuses("and with the target's reason when it states one",
                SAMPLE + '\n[[entity]]\nkind = "publisher"\nkey = "p"\nperiod_ms = 1\ndocument_bytes = 1\n',
                "the target has no clock")
    finally:
        TARGETS["slot"]["entity_kinds"] = built
        TARGETS["slot"]["refused"].pop("publisher", None)

    # A liveliness token is a key, declared on every session, that the router drops with the session.
    tok = '\n[[entity]]\nkind = "liveliness-token"\nkey = "lab/alive/a"\n'
    expect("a token is a valid entity", problems(SAMPLE + tok) == [])
    toks = emit("n", wz_config.read_decl_toml(SAMPLE + tok + tok.replace("lab/alive/a", "lab/alive/b")), sha)
    expect("the tokens are generated by key, in the order they are declared",
           'pub const TOKEN_KEYS: [&str; 2] = ["lab/alive/a", "lab/alive/b"];' in toks
           and "pub const TOKENS: usize = 2;" in toks)
    expect("a node with no token declares none",
           "pub const TOKENS: usize = 0;" in rs and "pub const TOKEN_KEYS: [&str; 0] = [];" in rs)
    expect("a token decides no budget and no cell",
           budgets(wz_config.read_decl_toml(SAMPLE + tok), decl) == budgets(data, decl)
           and "pub const CELLS: usize = 0;" in emit("n", wz_config.read_decl_toml(SAMPLE + tok), sha))
    expect("a node with a token is built with the token feature, and no other is",
           features_of(wz_config.read_decl_toml(SAMPLE + tok)) == ["declared", "token"]
           and features_of(data) == ["declared"])
    expect("the features are the ones each kind asks for, in a fixed order",
           features_of(wz_config.read_decl_toml((
               SAMPLE + tok + '\n[[entity]]\nkind = "querier"\nkey = "lab/ask/val"\nperiod_ms = 500\n'
               "timeout_ms = 1000\nreply_bytes = 32\n").replace("tcp/", "tls/")))
           == ["declared", "tls", "get", "token"])
    refuses("a token with no key", SAMPLE + '\n[[entity]]\nkind = "liveliness-token"\n', "key")
    refuses("a token that is a pattern", SAMPLE + tok.replace("lab/alive/a", "lab/alive/*"), "is a pattern")
    refuses("a token that is a pattern with $", SAMPLE + tok.replace("lab/alive/a", "lab/$*"), "is a pattern")
    refuses("a token with a document", SAMPLE + tok + "document_bytes = 4\n", "has no `document_bytes`")
    refuses("a token with a sample size", SAMPLE + tok + "sample_bytes = 4\n", "has no `sample_bytes`")
    refuses("a token with a source", SAMPLE + tok + 'from = "x"\n', "has no `from`")
    refuses("a token with a period", SAMPLE + tok + "period_ms = 4\n", "only a publisher or a querier has `period_ms`")
    refuses("two tokens of one key", SAMPLE + tok + tok, "declared twice")
    expect("a token and a publisher of one key are not a duplicate",
           problems(SAMPLE + tok + '\n[[entity]]\nkind = "publisher"\nkey = "lab/alive/a"\nperiod_ms = 5\n'
                    "document_bytes = 1\n") == [])
    refuses("more tokens than a session establishing declares",
            SAMPLE + "".join(tok.replace("lab/alive/a", f"lab/alive/{i}") for i in range(5)),
            "5 liveliness tokens")

    # A querier asks a key every period and keeps the latest reply in a cell.
    ask = ('\n[[entity]]\nkind = "querier"\nkey = "lab/ask/val"\nperiod_ms = 500\ntimeout_ms = 1000\n'
           "reply_bytes = 32\n")
    expect("a querier is a valid entity", problems(SAMPLE + ask) == [])
    asked = emit("n", wz_config.read_decl_toml(SAMPLE + ask), sha)
    expect("the querier, its period, its timeout and its reply size are generated",
           'pub const QUERIED: [(&str, u32, u32, usize); 1] = [("lab/ask/val", 500, 1000, 32)];' in asked
           and "pub const QUERIERS: usize = 1;" in asked and "pub const CELLS: usize = 1;" in asked)
    expect("the cell of a querier is as large as it asks, and no node with none has a querier",
           "pub const SAMPLE_MAX: usize = 32;" in asked and "pub const QUERIERS: usize = 0;" in rs)
    expect("a querier is a pattern-able key: it asks for everything under it",
           problems(SAMPLE + ask.replace("lab/ask/val", "lab/ask/**")) == [])
    expect("a node that asks is built with get, and no other is",
           features_of(wz_config.read_decl_toml(SAMPLE + ask)) == ["declared", "get"]
           and features_of(data) == ["declared"]
           and features_of(wz_config.read_decl_toml((SAMPLE + ask).replace("tcp/", "tls/"))) == ["declared", "tls", "get"])
    expect("the pending rows its queries can fill are counted from the periods that fit in a timeout",
           pending_need(wz_config.read_decl_toml(SAMPLE + ask)["entity"]) == 3)
    expect("an image whose table holds them is left as it is",
           "MAX_PENDING_QUERIES" not in budgets(wz_config.read_decl_toml(SAMPLE + ask), decl))
    slow = SAMPLE + ask.replace("period_ms = 500", "period_ms = 1000").replace("timeout_ms = 1000", "timeout_ms = 60000")
    expect("one whose table is too small gets the rows the querier needs",
           budgets(wz_config.read_decl_toml(slow), decl)["MAX_PENDING_QUERIES"] == 61)
    both = SAMPLE + sub + ask
    expect("the cells are the subscriptions' and then the queriers', and a mirror may answer from a querier",
           problems(both + '\n[[entity]]\nkind = "queryable"\nkey = "lab/ask/val"\nfrom = "lab/ask/val"\n') == []
           and 'pub const MIRRORED: [(&str, usize); 1] = [("lab/ask/val", 1)];' in emit(
               "n", wz_config.read_decl_toml(both + '\n[[entity]]\nkind = "queryable"\nkey = "lab/ask/val"\n'
                                             'from = "lab/ask/val"\n'), sha)
           and "pub const CELLS: usize = 2;" in emit("n", wz_config.read_decl_toml(both), sha))
    refuses("a querier with no period", SAMPLE + ask.replace("period_ms = 500\n", ""), "period_ms is None")
    refuses("a querier with no timeout", SAMPLE + ask.replace("timeout_ms = 1000\n", ""), "timeout_ms is None")
    refuses("a timeout above the target's", SAMPLE + ask.replace("1000", "60001"), "timeout_ms is 60001")
    refuses("a querier that keeps nothing", SAMPLE + ask.replace("reply_bytes = 32", "reply_bytes = 0"),
            "reply_bytes is 0")
    refuses("a querier that keeps more than a cell", SAMPLE + ask.replace("= 32", "= 4097"), "reply_bytes is 4097")
    refuses("a querier with a document", SAMPLE + ask + "document_bytes = 4\n", "has no `document_bytes`")
    refuses("a querier with a source", SAMPLE + ask + 'from = "lab/in/a"\n', "has no `from`")
    refuses("a timeout on a publisher", SAMPLE + "\n[[entity]]\nkind = \"publisher\"\nkey = \"lab/o\"\n"
            "period_ms = 5\ndocument_bytes = 1\ntimeout_ms = 5\n", "only a querier has `timeout_ms`")
    refuses("a reply size on a subscriber", SAMPLE + sub + "reply_bytes = 5\n", "only a querier has `reply_bytes`")
    refuses("two queriers of one key", SAMPLE + ask + ask, "declared twice")
    refuses("a subscription and a querier of one key", SAMPLE + sub + ask.replace("lab/ask/val", "lab/in/a"),
            "names the cell of a subscriber too")
    refuses("more queriers than the task cell keeps",
            SAMPLE + "".join(ask.replace("lab/ask/val", f"lab/ask/{i}") for i in range(5)), "5 queriers")
    refuses("a mirror of a querier that keeps more than a reply holds",
            SAMPLE + ask.replace("= 32", "= 2048") + '\n[[entity]]\nkind = "queryable"\nkey = "m"\n'
            'from = "lab/ask/val"\n', "more than a reply holds")
    refuses("a limit stated below the pending rows the querier needs",
            SAMPLE.replace("MAX_QUERYABLES = 2", "MAX_QUERYABLES = 2\nMAX_PENDING_QUERIES = 2") + ask,
            "states MAX_PENDING_QUERIES = 2")

    # A publisher puts a stream of its own on one key: a document every period, at its least.
    pub = '\n[[entity]]\nkind = "publisher"\nkey = "lab/out/beat"\nperiod_ms = 200\ndocument_bytes = 8\n'
    expect("a publisher is a valid entity", problems(SAMPLE + pub) == [])
    puts = emit("n", wz_config.read_decl_toml(SAMPLE + pub), sha)
    published = f"pub const PUBLISHED: [(&str, {PUBLISHER}::Process, usize, Option<{PUBLISHER}::Fill>); "
    expect("the publisher, its period and its document are generated",
           published + '1] = [("lab/out/beat", ' + f"{PUBLISHER}::Process::Periodic {{ gap_nanos: 200000000 }}, "
           "8, None)];" in puts and "pub const PUBLISHERS: usize = 1;" in puts)
    expect("a node with no publisher declares none",
           "pub const PUBLISHERS: usize = 0;" in rs and published + "0] = [];" in rs)
    expect("a publisher decides no budget", budgets(wz_config.read_decl_toml(SAMPLE + pub), decl)
           == budgets(data, decl))
    refuses("a publisher with no period", SAMPLE + pub.replace("period_ms = 200\n", ""),
            "state exactly one of `period_ms`, `rate_per_s`")
    refuses("a period of zero", SAMPLE + pub.replace("200", "0"), "period_ms is 0")
    refuses("a period above the target's", SAMPLE + pub.replace("200", "3600001"), "period_ms is 3600001")
    refuses("a publisher with no document", SAMPLE + pub.replace("document_bytes = 8\n", ""),
            "state exactly one of `document_bytes`, `payload_bytes`")
    refuses("a document above what a put carries", SAMPLE + pub.replace("= 8\n", "= 1025\n"), "document_bytes is 1025")

    # The stream's words are the traffic driver's, and a rate is its digits: the gaps below are the
    # ones `wz_workload::arrivals` holds in `a_rate_gives_its_gap_exactly`.
    for text, gap in (("100", 10_000_000), ("0.5", 2_000_000_000), ("3", 333_333_333), ("0.1", 10_000_000_000),
                      ("1000000", 1_000), ("007.250", 137_931_034)):
        expect(f"the rate {text} gives the workload's gap", rate_gap_ns(text) == (gap, None))
    for bad in ("", ".5", "5.", "-1", "+1", "1e3", "1.2.3", " 1", "0x10", "١", 2.5, 3):
        expect(f"{bad!r} is not a rate", rate_gap_ns(bad)[0] is None)
    expect("a rate of nothing is refused as zero", rate_gap_ns("0.000")[1] == "must be greater than zero")
    expect("a rate of more digits than a mantissa holds is refused",
           rate_gap_ns("1234567890.123456789")[1] == "has more than 18 significant digits")
    rated = pub.replace("period_ms = 200", 'rate_per_s = "3"')
    expect("a publisher at a rate is valid", problems(SAMPLE + rated) == [])
    expect("and its gap is the rate's",
           f"{PUBLISHER}::Process::Periodic {{ gap_nanos: 333333333 }}"
           in emit("n", wz_config.read_decl_toml(SAMPLE + rated), sha))
    refuses("a period and a rate", SAMPLE + pub + 'rate_per_s = "3"\n', "not both")
    refuses("a rate above the millisecond's", SAMPLE + rated.replace('"3"', '"1001"'), "a gap of 999000 ns")
    expect("a rate of a thousand a second is the slot clock's floor",
           problems(SAMPLE + rated.replace('"3"', '"1000"')) == [])
    try:
        wz_config.read_decl_toml(SAMPLE + rated.replace('"3"', "2.5"))
    except ValueError as err:
        expect(f"a rate written as a float is not read at all ({err})", "not a string, integer" in str(err))
    else:
        expect("a rate written as a float is not read at all", False)
    refuses("a rate written as an integer", SAMPLE + rated.replace('"3"', "3"), "not a positive decimal")
    poisson = rated + 'arrivals = "poisson"\narrival_seed = 7\n'
    expect("a Poisson publisher is valid, its mean the rate's gap and its seed the declaration's",
           f"{PUBLISHER}::Process::Poisson {{ mean_gap_nanos: 333333333, seed: 7 }}"
           in emit("n", wz_config.read_decl_toml(SAMPLE + poisson), sha) and problems(SAMPLE + poisson) == [])
    refuses("a Poisson publisher with no seed", SAMPLE + rated + 'arrivals = "poisson"\n', "arrival_seed is None")
    refuses("a seed of periodic arrivals", SAMPLE + rated + "arrival_seed = 7\n",
            "`arrival_seed` is read only when `arrivals` is 'poisson'")
    burst = pub + 'arrivals = "burst"\nburst = 4\n'
    expect("a burst publisher is valid, its size and gap the declaration's",
           f"{PUBLISHER}::Process::Burst {{ size: 4, gap_nanos: 200000000 }}"
           in emit("n", wz_config.read_decl_toml(SAMPLE + burst), sha) and problems(SAMPLE + burst) == [])
    refuses("a burst of periodic arrivals", SAMPLE + pub + "burst = 4\n", "`burst` is read only when")
    refuses("an arrival process the driver does not have", SAMPLE + pub + 'arrivals = "steady"\n',
            "not one of periodic, poisson, burst")
    made = pub.replace("document_bytes = 8", "payload_bytes = 16")
    expect("a publisher of a made body is valid, the counter its fill when it names none",
           f"16, Some({PUBLISHER}::Fill::Counter))" in emit("n", wz_config.read_decl_toml(SAMPLE + made), sha)
           and problems(SAMPLE + made) == [])
    seeded = made + 'fill = "seeded"\nseed = 9\n'
    expect("a seeded fill carries its seed",
           f"16, Some({PUBLISHER}::Fill::Seeded {{ seed: 9 }}))"
           in emit("n", wz_config.read_decl_toml(SAMPLE + seeded), sha))
    refuses("a seeded fill with no seed", SAMPLE + made + 'fill = "seeded"\n', "seed is None")
    refuses("a seed of a counter", SAMPLE + made + "seed = 9\n", "`seed` is read only when `fill` is 'seeded'")
    refuses("a fill of a document", SAMPLE + pub + 'fill = "zero"\n', "`fill` is read only when `payload_bytes` is stated")
    refuses("a document and a made body", SAMPLE + made + "document_bytes = 8\n", "not both")
    refuses("a made body above what a put carries", SAMPLE + made.replace("= 16", "= 1025"), "payload_bytes is 1025")
    refuses("a publisher of a pattern", SAMPLE + pub.replace("lab/out/beat", "lab/out/*"), "is a pattern")
    refuses("a publisher of a pattern with $", SAMPLE + pub.replace("lab/out/beat", "lab/out/$*"), "is a pattern")
    refuses("a publisher with a source", SAMPLE + pub + 'from = "lab/in/a"\n', "has no `from`")
    refuses("a publisher with a sample size", SAMPLE + pub + "sample_bytes = 4\n", "has no `sample_bytes`")
    refuses("a period on a queryable", SAMPLE.replace("512", "512\nperiod_ms = 5"),
            "only a publisher or a querier has `period_ms`")
    refuses("a period on a subscriber", SAMPLE + sub + "period_ms = 5\n",
            "only a publisher or a querier has `period_ms`")
    refuses("two publishers of one key", SAMPLE + pub + pub, "declared twice")
    refuses("more publishers than the task cell keeps",
            SAMPLE + "".join(pub.replace("lab/out/beat", f"lab/out/{i}") for i in range(5)), "5 publishers")
    expect("a publisher and a subscriber of one key are not a duplicate",
           problems(SAMPLE + sub + pub.replace("lab/out/beat", "lab/in/a")) == [])
    refuses("a subscription with no size", SAMPLE + '\n[[entity]]\nkind = "subscriber"\nkey = "lab/in/a"\n',
            "sample_bytes is None")
    refuses("a subscription of no bytes", SAMPLE + sub.replace("64", "0"), "sample_bytes is 0")
    refuses("a subscription above the target's cell", SAMPLE + sub.replace("64", "4097"), "sample_bytes is 4097")
    refuses("a subscription with a document", SAMPLE + sub + "document_bytes = 4\n", "has no `document_bytes`")
    refuses("a subscription with a source", SAMPLE + sub + 'from = "lab/in/a"\n', "has no `from`")
    refuses("a queryable with a sample size", SAMPLE.replace("512", "512\nsample_bytes = 4"), "has no `sample_bytes`")
    refuses("a mirror of a subscription nobody declared", SAMPLE + sub + mirror.replace('from = "lab/in/a"',
            'from = "lab/in/zzz"'), "not the key of a subscription")
    refuses("a mirror that is also a document", SAMPLE + sub + mirror + "document_bytes = 4\n", "not both")
    refuses("a mirror of a subscription that keeps more than a reply holds",
            SAMPLE + sub.replace("64", "2048") + mirror, "more than a reply holds")
    refuses("two subscriptions of one key", SAMPLE + sub + sub, "declared twice")
    expect("a subscription and a queryable of one key are not a duplicate",
           problems(SAMPLE + sub + mirror) == [])
    refuses("a limit stated below what the entities need",
            SAMPLE.replace("MAX_QUERYABLES = 2", "MAX_QUERYABLES = 2\nMAX_SUBSCRIPTIONS = 1") + sub
            + '\n[[entity]]\nkind = "subscriber"\nkey = "lab/in/b"\nsample_bytes = 4\n',
            "states MAX_SUBSCRIPTIONS = 1")
    refuses("a kind outside the vocabulary", SAMPLE.replace('kind = "queryable"', 'kind = "queryble"'),
            "not one of publisher")
    refuses("a locator with no scheme", SAMPLE.replace("tcp/10.0.0.1:7447", "10.0.0.1:7447"), "locator")
    refuses("a scheme the target does not dial", SAMPLE.replace("tcp/", "quic/"), "scheme `quic`")
    refuses("an octet above 255", SAMPLE.replace("10.0.0.1", "10.0.0.256"), "octet above 255")
    refuses("port zero", SAMPLE.replace(":7447", ":0"), "port outside")
    refuses("a second endpoint", SAMPLE + '\n[[endpoint]]\nrole = "dial"\nlocator = "tcp/10.0.0.2:7447"\n',
            "more than 1 `dial`")
    refuses("no endpoint", SAMPLE.replace('[[endpoint]]\nrole = "dial"\nlocator = "tcp/10.0.0.1:7447"\n', ""),
            "no endpoint")
    # Decision D7, the third transport: the peers a build declares and holds by their zid.
    peer = '\n[[endpoint]]\nrole = "peer"\nzid = "a1b2c3"\nlocator = "tls/10.0.0.9:7447"\n'
    expect("a declared peer is a valid declaration", problems(SAMPLE + peer) == [])
    peered = emit("n", wz_config.read_decl_toml(SAMPLE + peer), sha)
    expect("a peer is generated as its zid's sixteen bytes (the u128's little-endian) and its locator",
           "pub const PEERS: usize = 1;" in peered
           and 'pub const PEER_NODES: [([u8; 16], &str); 1] = [([195, 178, 161, 0, 0, 0, 0, 0, 0, 0, 0, 0, '
           '0, 0, 0, 0], "tls/10.0.0.9:7447")];' in peered)
    expect("a peer holds a session of its own", "pub const SESSIONS: usize = DIALS + PEERS + ACCEPTS;" in peered)
    expect("a peer is secure whatever the router is", "pub const TLS: bool = true;" in peered)
    expect("a node with no peer declares none", "pub const PEERS: usize = 0;" in rs
           and "pub const PEER_NODES: [([u8; 16], &str); 0] = [];" in rs)
    expect("a peer is built with the secure channel", "tls" in features_of(wz_config.read_decl_toml(SAMPLE + peer)))
    expect("a peer raises the budget of nodes held by their zid when none is stated",
           "WZ_LIMIT_MAX_PEER_NODES=1" in env_lines(wz_config.read_decl_toml(SAMPLE + peer), decl))
    refuses("a peer named by a zid with a leading zero", SAMPLE + peer.replace("a1b2c3", "0a1b2c3"), "lowercase hex")
    refuses("a peer named by an uppercase zid", SAMPLE + peer.replace("a1b2c3", "A1B2C3"), "lowercase hex")
    refuses("a peer with no zid", SAMPLE + peer.replace('zid = "a1b2c3"\n', ""), "lowercase hex")
    refuses("a peer over a stream with no secure channel", SAMPLE + peer.replace("tls/", "tcp/"), "dialled over `tls`")
    refuses("a zid declared twice", SAMPLE + peer + peer, "declared twice")
    refuses("a zid on a router", SAMPLE.replace('role = "dial"', 'role = "dial"\nzid = "a1"'), "only a `peer`")
    refuses("more peers than the declaration's own budget",
            SAMPLE.replace("MAX_QUERYABLES = 2", "MAX_QUERYABLES = 2\nMAX_PEER_NODES = 1")
            + peer + peer.replace("a1b2c3", "d4e5f6"), "MAX_PEER_NODES is 1")
    # Decision D12: the nodes that may command the lifecycle verbs in band.
    commander = '\n[[endpoint]]\nrole = "commander"\nzid = "1f"\nverbs = "open, status"\n'
    secured = SAMPLE.replace("tcp/10.0.0.1:7447", "tls/10.0.0.1:7447")
    expect("a commander over a secure channel is a valid declaration", problems(secured + commander) == [])
    commanded = emit("n", wz_config.read_decl_toml(secured + commander), sha)
    zid_1f = "[31, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]"
    expect("a commander is generated per verb, as its zid's sixteen bytes",
           f"pub const COMMANDERS_OPEN: [[u8; 16]; 1] = [{zid_1f}];" in commanded
           and f"pub const COMMANDERS_STATUS: [[u8; 16]; 1] = [{zid_1f}];" in commanded
           and "pub const COMMANDERS_CLOSE: [[u8; 16]; 0] = [];" in commanded
           and "pub const COMMANDERS_RESET: [[u8; 16]; 0] = [];" in commanded)
    expect("a node that names no commander generates no list", "COMMANDERS_" not in emit(
        "n", wz_config.read_decl_toml(secured), sha))
    expect("a commander is not a place the node reaches, so it holds no session and no peer budget",
           "pub const PEERS: usize = 0;" in commanded and "pub const SESSIONS: usize = DIALS + PEERS + ACCEPTS;"
           in commanded)
    refuses("a commander on a node with no secure channel", SAMPLE + commander, "only a secure channel proves")
    refuses("a commander of a verb there is not", secured + commander.replace("open, status", "hold"),
            "not a comma-separated list")
    refuses("a commander of no verb", secured + commander.replace('verbs = "open, status"\n', ""),
            "not a comma-separated list")
    # A querier of a lifecycle verb states the verb, the node asked and the node it is about, and the
    # generator makes the key; `self` is ended with the node's zid when it runs.
    verb_ask = ('\n[[entity]]\nkind = "querier"\nverb = "close"\nof = "a1b2c3"\nabout = "d4"\n'
                "period_ms = 500\ntimeout_ms = 1000\nreply_bytes = 64\n")
    asking = SAMPLE + peer + verb_ask
    expect("a querier of a verb is a valid entity", problems(asking) == [])
    made = emit("n", wz_config.read_decl_toml(asking), sha)
    expect("its key is made from its words, as a node reads a verb's key",
           '[("@/a1b2c3/client/session/close/d4", 500, 1000, 64)]' in made
           and "pub const QUERIED_ABOUT_SELF: [bool; 1] = [false];" in made)
    itself = asking.replace('about = "d4"', 'about = "self"')
    made = emit("n", wz_config.read_decl_toml(itself), sha)
    expect("a querier about self is generated up to its last chunk, which the node ends",
           '[("@/a1b2c3/client/session/close/", 500, 1000, 64)]' in made
           and "pub const QUERIED_ABOUT_SELF: [bool; 1] = [true];" in made)
    image_key_bytes = limit_values(decl, {}, image_limits(TARGETS["slot"]))[0]["MAX_KEYEXPR_BYTES"]
    expect("the node holds the longest key a querier about self can ask",
           budgets(wz_config.read_decl_toml(itself), decl).get("MAX_KEYEXPR_BYTES", image_key_bytes)
           >= len("@/a1b2c3/client/session/close/") + 32)
    long_of = "f" * 32
    far = itself.replace("a1b2c3", long_of).replace('verb = "close"', 'verb = "reset"\ngeneration = '
                                                     f"{2**63 - 1}")
    far_key = len(f"@/{long_of}/client/session/reset/{2**63 - 1}/") + 32
    expect("a key longer than the image holds raises the node's key budget when none is stated",
           far_key <= image_key_bytes
           or budgets(wz_config.read_decl_toml(far), decl)["MAX_KEYEXPR_BYTES"] == far_key)
    refuses("a key longer than the declaration's own key budget",
            far.replace("MAX_QUERYABLES = 2", "MAX_QUERYABLES = 2\nMAX_KEYEXPR_BYTES = 64"),
            "is longer than MAX_KEYEXPR_BYTES (64)")
    reset = asking.replace('verb = "close"', 'verb = "reset"\ngeneration = 7')
    expect("a reset carries its generation before the node it is about",
           '"@/a1b2c3/client/session/reset/7/d4"' in emit("n", wz_config.read_decl_toml(reset), sha))
    passive = asking.replace('verb = "close"', 'verb = "open"\nmode = "passive"')
    expect("a passive open carries the word before the node it is about",
           '"@/a1b2c3/client/session/open/passive/d4"' in emit("n", wz_config.read_decl_toml(passive), sha))
    router = asking.replace('verb = "close"', 'verb = "status"\nwhatami = "router"')
    expect("the role the asked node answers under is the declaration's to name",
           '"@/a1b2c3/router/session/status/d4"' in emit("n", wz_config.read_decl_toml(router), sha))
    expect("the vocabulary states the querier's verb form and the key it makes",
           vocabulary("slot", decl)["entities"]["querier"]["one_of"] == [["key", "verb"]]
           and "HOST-WZ-QUERIER" in vocabulary("slot", decl)["verdicts"]["key"])
    refuses("a verb asked of a node the node does not hold", asking.replace('of = "a1b2c3"', 'of = "e5"'),
            "which no `peer` endpoint")
    refuses("a verb about something that is no node", asking.replace('about = "d4"', 'about = "everyone"'),
            "neither a zid nor `self`")
    refuses("a verb there is not", asking.replace('verb = "close"', 'verb = "hold"'), "not one of")
    refuses("a reset with no generation", asking.replace('verb = "close"', 'verb = "reset"'),
            "generation is None")
    refuses("a generation on a close", asking.replace('verb = "close"', 'verb = "close"\ngeneration = 7'),
            "`generation` is read only when `verb` is 'reset'")
    refuses("a mode on a status", asking.replace('verb = "close"', 'verb = "status"\nmode = "passive"'),
            "`mode` is read only when `verb` is 'open'")
    refuses("a querier with both a key and a verb", asking.replace('verb = "close"', 'key = "lab/x"\nverb = "close"'),
            "state exactly one of `key`, `verb`, not both")
    refuses("a node about itself in a closed key set",
            itself.replace("[node]", '[policy]\nkey-set = "closed"\n\n[node]'), "a closed key set lists")
    refuses("a commander named by a zid with a leading zero", secured + commander.replace('"1f"', '"01f"'),
            "lowercase hex")
    refuses("a commander named twice for a verb", secured + commander + commander.replace("open, status", "open"),
            "already a commander of `open`")
    expect("a commander of another verb is not a repeat",
           problems(secured + commander + commander.replace("open, status", "close")) == [])
    refuses("a commander with a locator", secured + commander + 'locator = "tls/10.0.0.9:7447"\n',
            "a commander has no locator")
    expect("a commander's locator is refused once, by the commander's own condition",
           not any("endpoint has `locator`" in p
                   for p in problems(secured + commander + 'locator = "tls/10.0.0.9:7447"\n')))
    refuses("a commander of every verb by a wildcard", secured + commander.replace("open, status", "*"),
            "not a comma-separated list")
    refuses("more commanders than the target holds",
            secured + "".join(commander.replace('"1f"', f'"{n:x}"') for n in range(0x10, 0x19)),
            "more than 8 `commander`")
    refuses("a node of commanders alone",
            SAMPLE.replace('[[endpoint]]\nrole = "dial"\nlocator = "tcp/10.0.0.1:7447"\n', "") + commander,
            "no endpoint")
    refuses("a key with an empty chunk", SAMPLE.replace("lab/doc/a", "lab//a"), "empty chunk")
    refuses("a key with a space", SAMPLE.replace("lab/doc/a", "lab doc"), "character a key expression does not")
    refuses("a key longer than the limit", SAMPLE.replace("lab/doc/a", "k" * 300), "MAX_KEYEXPR_BYTES")
    expect("the image's own budget is the baseline, read from its cargo config",
           image_limits(TARGETS["slot"])["MAX_KEYEXPR_BYTES"] == 64)
    refuses("a key over the image's budget, which is below the registry's default",
            SAMPLE.replace("lab/doc/a", "k" * 65), "MAX_KEYEXPR_BYTES (64)")
    expect("a node that states a larger budget holds that key",
           problems(SAMPLE.replace("lab/doc/a", "k" * 65).replace("MAX_QUERYABLES = 2", "MAX_QUERYABLES = 2\nMAX_KEYEXPR_BYTES = 128"))
           == [])
    refuses("a duplicate key", SAMPLE +'\n[[entity]]\nkind = "queryable"\nkey = "lab/doc/a"\ndocument_bytes = 1\n',
            "declared twice")
    refuses("a document above the node's storage", SAMPLE.replace("512", "4097"), "document_bytes")
    refuses("more queryables than the registry holds",
            SAMPLE + '\n[[entity]]\nkind = "queryable"\nkey = "lab/b"\ndocument_bytes = 1\n'
            '\n[[entity]]\nkind = "queryable"\nkey = "lab/c"\ndocument_bytes = 1\n', "MAX_QUERYABLES")
    refuses("a budget no limit has", SAMPLE.replace("MAX_QUERYABLES = 2", "MAX_NOTHING = 2"), "not a limit")
    refuses("a budget of zero", SAMPLE.replace("MAX_QUERYABLES = 2", "MAX_QUERYABLES = 0"), "positive integer")
    refuses("a key the table does not have", SAMPLE.replace('help = "A node."', 'help = "A node."\ncolour = "red"'),
            "not a key of [node]")
    refuses("a table the declaration does not have", SAMPLE + "\n[extra]\nx = 1\n", "not a table")
    refuses("a policy no catalogue has", SAMPLE + '\n[policy]\nno-such-policy = "on"\n', "not a policy")
    refuses("a bool policy that is not on or off",
            SAMPLE + '\n[policy]\ndeclaration-sync-pacing = "yes"\n', "one of on, off")
    refuses("a bool policy stated as a number",
            SAMPLE + "\n[policy]\ndeclaration-sync-pacing = 1\n", "one of on, off")
    refuses("a choice policy outside its choices",
            SAMPLE + '\n[policy]\nmulticast-loopback = "sometimes"\n', "one of os-default, on, off")
    expect("a bool policy and a choice policy state their values",
           problems(SAMPLE + '\n[policy]\ndeclaration-sync-pacing = "on"\nmulticast-loopback = "off"\n') == [])

    # A node that states a closed key set carries its table, and is held to what the table can carry;
    # one that does not has no key set module and is held to nothing new.
    closed = SAMPLE + '\n[policy]\nkey-set = "closed"\n'
    expect("a node that states a closed key set is valid", problems(closed) == [])
    closed_rs = emit("n", wz_config.read_decl_toml(closed), sha)
    expect("it carries its table, and `CLOSED` is `Some` of it",
           "pub const CATALOGUE: KeyCatalogue<'static>" in closed_rs
           and "pub const CLOSED: Option<&'static KeyCatalogue<'static>> = Some(&CATALOGUE);" in closed_rs
           and '"lab/doc/a",' in closed_rs)
    expect("a node that states none has no key set module at all, so it compiles without the feature",
           "key_set" not in rs and "CATALOGUE" not in rs and "CLOSED" not in rs)
    refuses("a closed node's key that is not canonical",
            closed.replace("lab/doc/a", "lab/**/*"), "key set: ")
    refuses("a closed node's wildcard that nothing concrete meets",
            closed.replace("lab/doc/a", "lab/doc/*"), "no concrete key")
    expect("the same keys in an open node are not held to it",
           problems(SAMPLE.replace("lab/doc/a", "lab/doc/*")) == [])

    # An allowance: what a peer the node declares may publish, over its closed key set.
    allow = '\n[[allow]]\npeer = "a1b2c3"\nops = ["publish"]\nkeys = ["lab/doc/a"]\n'
    expect("a closed node may allow a peer it declares", problems(closed + peer + allow) == [])
    allowed_rs = emit("n", wz_config.read_decl_toml(closed + peer + allow), sha)
    expect("its table carries the allowance, and `ALLOWED_PEERS` is `Some` of it",
           "pub const PEER_ALLOWANCE" in allowed_rs and "Some(&PEER_ALLOWANCE)" in allowed_rs)
    expect("a closed node with no allowance has `ALLOWED_PEERS = None`",
           "ALLOWED_PEERS" in closed_rs and "PEER_ALLOWANCE" not in closed_rs)
    refuses("an allowance for a peer the node does not declare", closed + allow, "not a peer endpoint")
    refuses("an allowance in a node that states no closed key set", SAMPLE + peer + allow, "over a closed key set")
    refuses("an allowance of a key nothing concrete meets",
            closed + peer + allow.replace("lab/doc/a", "zzz/**"), "allows nothing")
    refuses("no help", SAMPLE.replace('help = "A node."\n', ""), "help is missing")
    refuses("no node table", "schema = 1\n[limits]\nMAX_QUERYABLES = 2\n", "no [node] table")
    refuses("a declaration that states no schema", SAMPLE.replace("schema = 1\n", ""), "schema is None")
    refuses("a declaration of a schema this reader does not know", SAMPLE.replace("schema = 1", "schema = 2"),
            "schema is 2")

    # The generated copy is held to the declaration: missing, stale and stray are each a finding.
    with tempfile.TemporaryDirectory(prefix="wz-node-") as tmp:
        directory = pathlib.Path(tmp)
        (directory / "n.toml").write_text(SAMPLE, encoding="utf-8")
        expect("a declaration with no generated file fails the check", check(decl, directory) == 1)
        expect("writing generates the file", write(decl, directory) == 0)
        expect("the generated file is current", check(decl, directory) == 0)
        generated_path("n", directory).write_text("// edited by hand\n", encoding="utf-8")
        expect("a hand-edited generated file is stale", check(decl, directory) == 1)
        write(decl, directory)
        view = resolve("n", decl, directory)
        expect("a node resolves to the digest of its file", view["declaration_sha256"] == digest("n", directory))
        expect("a tcp node is built with the declared feature alone and asks for a tcp socket",
               view["features"] == ["declared"] and view["facilities"] == ["sockets-tcp"])
        expect("a tcp node requires entropy and its socket, and no thread, on every run, and nothing more",
               view["requires"] == ["entropy", "sockets-tcp"] and view["may_require"] == [])
        expect("a stated budget is the environment of the build", view["limits"] == {"WZ_LIMIT_MAX_QUERYABLES": "2"})
        expect("a node that states no policy is built with upstream's", view["policies"] == {})
        (directory / "n.toml").write_text(
            SAMPLE + '\n[policy]\nmulticast-loopback = "off"\ndeclaration-sync-pacing = "on"\n',
            encoding="utf-8",
        )
        write(decl, directory)
        expect("a stated policy is the environment of the build, in the catalogue's order",
               list(resolve("n", decl, directory)["policies"].items())
               == [("WZ_POLICY_MULTICAST_LOOPBACK", "off"), ("WZ_POLICY_DECLARATION_SYNC_PACING", "on")])
        (directory / "n.toml").write_text(SAMPLE, encoding="utf-8")
        write(decl, directory)
        (directory / "n.toml").write_text(SAMPLE.replace("tcp/", "tls/"), encoding="utf-8")
        try:
            resolve("n", decl, directory)
        except ValueError as err:
            expect("an edited declaration is stale until it is generated again", "stale" in str(err))
        else:
            raise AssertionError("an edited declaration resolved against its old generated file")
        write(decl, directory)
        tls = resolve("n", decl, directory)
        expect("a tls node adds the tls feature and still asks only for a stream socket",
               tls["features"] == ["declared", "tls"] and tls["facilities"] == ["sockets-tcp"])
        (directory / "n.toml").write_text(SAMPLE.replace("tcp/", "udp/"), encoding="utf-8")
        write(decl, directory)
        udp = resolve("n", decl, directory)
        expect("a udp node asks for a datagram socket and requires no stream socket",
               udp["facilities"] == ["sockets-udp"] and udp["requires"] == ["entropy", "sockets-udp"])
        (directory / "n.toml").write_text(SAMPLE, encoding="utf-8")
        write(decl, directory)
        (directory / "generated" / "gone.rs").write_text("", encoding="utf-8")
        expect("a generated file with no declaration is a finding", check(decl, directory) == 1)
        (directory / "generated" / "gone.rs").unlink()
        (directory / "n.toml").write_text(SAMPLE.replace('"slot"', '"heap"'), encoding="utf-8")
        before = generated_path("n", directory).read_text(encoding="utf-8")
        expect("a declaration that does not validate is not written", write(decl, directory) == 1)
        expect("and leaves the file as it was", generated_path("n", directory).read_text(encoding="utf-8") == before)

    # Every registered declaration validates and its tracked file is current.
    expect("every registered declaration validates and is current", check(decl) == 0)

    # The vocabulary a consumer reads is what the validator holds: every integer of every word the
    # target builds is accepted at the bound the vocabulary states and refused, by its name, one past.
    vocab = vocabulary("slot", decl)
    expect("the vocabulary states its own shape's number, this reader's schema and its target",
           vocab["vocabulary_schema"] == VOCABULARY_SCHEMA and vocab["schema"] == DECLARATION_SCHEMA
           and vocab["target"] == "slot")
    # The number names the shape it states: a shape-2 field is what each new field of shape 2 is, and
    # a shape-3 field what shape 3 made of it.
    expect("the shape the vocabulary_schema names is the one printed",
           VOCABULARY_SCHEMA == 3
           and vocab["endpoints"]["commander"]["keys"]["verbs"]["value"] == "words"
           and "conditions" in vocab["endpoints"]["commander"]
           and all(isinstance(group, list) for e in vocab["entities"].values() for group in e.get("one_of", []))
           and vocab["entities"]["publisher"]["keys"]["arrivals"]["value"] == "word"
           and vocab["entities"]["publisher"]["keys"]["rate_per_s"]["value"] == "rate"
           and "with" in vocab["entities"]["publisher"]["keys"]["seed"]
           and "group_refused_keys" in vocab["entities"]["publisher"])
    head = 'schema = 1\n\n[node]\nid = "n"\nhelp = "A node."\ntarget = "slot"\n'
    dial = '\n[[endpoint]]\nrole = "dial"\nlocator = "tcp/10.0.0.1:7447"\n'

    def toml_item(table: str, values: dict) -> str:
        return f"\n[[{table}]]\n" + "".join(
            f"{k} = {v!r}\n".replace("'", '"') if isinstance(v, str) else f"{k} = {v}\n" for k, v in values.items())

    def at_least(spec: dict, kind: str) -> object:
        return {"integer": spec.get("min"), "key": f"lab/v/{kind}", "key-expression": f"lab/v/{kind}",
                "word": spec.get("default", (spec.get("choices") or [None])[0]), "rate": "1", "decimal": "1", "text": "t", "hex": "00",
                "replay-key": "lab/v/replay", "peer-zid": "a1", "about": ABOUT_SELF}[spec["value"]]

    def stating(entry: dict, item: dict, key: str, value: object) -> dict:
        """`item` with `key` stated as `value`: the other keys of its `one_of` group left out, and
        what its `with` condition names stated so that it holds."""
        groups = [g for g in entry.get("one_of", []) if key in g]
        out = {k: v for k, v in item.items() if not any(k in g and k != key for g in groups)}
        condition = entry["keys"][key].get("with")
        if condition is not None and not holds(out, entry["keys"], condition):
            need = condition["key"]
            wanted = condition["in"][0] if "in" in condition else condition.get("value")
            out = stating(entry, out, need, wanted if wanted is not None else at_least(entry["keys"][need], kind))
        return {**out, key: value}

    # A replay holds a sample, and a sample belongs to a replay: each word is judged beside the least
    # of the other, so the arms below judge one word at a time.
    least_sample = toml_item("sample", {"replay": "lab/v/replay", "text": "t"})
    least_replay = toml_item("entity", {"kind": "replay", "key": "lab/v/replay"})

    def judge_word(kind: str, entry: dict, render) -> None:
        """Hold one word of the vocabulary to the validator: its least valid, each condition, word,
        rate and integer bound accepted where the vocabulary says and refused by name past it."""
        base = {k: at_least(s, kind) for k, s in entry["keys"].items() if s["required"] and "with" not in s}
        base = {"kind": kind, **base} if kind != "sample" else base
        for group in entry.get("one_of", []):
            base = stating(entry, base, group[0], at_least(entry["keys"][group[0]], kind))
        expect(f"a {kind} with the keys the vocabulary requires, at their least, is valid",
               problems(render(base)) == [])
        for key, spec in entry["keys"].items():
            if "with" in spec:
                stray = problems(render({**base, key: at_least(spec, kind)}))
                expect(f"a {kind}'s {key} where its condition does not hold is refused ({stray})",
                       any(f"`{key}` is read only when" in p for p in stray))
            if spec["value"] == "word":
                odd = problems(render(stating(entry, base, key, "odd")))
                expect(f"a {kind}'s {key} outside the vocabulary's words is refused by name ({odd})",
                       any(f"{key} is 'odd', not one of {', '.join(spec['choices'])}" in p for p in odd))
            if spec["value"] in ("decimal", "hex"):
                odd = problems(render(stating(entry, base, key, "1.")))
                expect(f"a {kind}'s {key} that is not one is refused by name ({odd})",
                       any(f"{key} is '1.'" in p for p in odd))
            if spec["value"] == "rate":
                fastest = 10**9 // spec["min_gap_ns"]
                expect(f"the vocabulary's shortest gap of a {kind}'s {key} is a whole rate",
                       rate_gap_ns(str(fastest)) == (spec["min_gap_ns"], None))
                at_max = problems(render(stating(entry, base, key, str(fastest))))
                past = problems(render(stating(entry, base, key, str(fastest + 1))))
                expect(f"a {kind}'s {key} at the vocabulary's shortest gap is valid ({at_max})", at_max == [])
                expect(f"a {kind}'s {key} past it is refused by name ({past})",
                       any(f"{key} is '{fastest + 1}'" in p for p in past))
            if spec["value"] != "integer":
                continue
            at_max = problems(render(stating(entry, base, key, spec["max"])))
            past = problems(render(stating(entry, base, key, spec["max"] + 1)))
            expect(f"a {kind}'s {key} at the vocabulary's bound {spec['max']} is valid ({at_max})",
                   not any(f"{key} is" in p for p in at_max))
            expect(f"a {kind}'s {key} one past the vocabulary's bound is refused by name ({past})",
                   any(f"{key} is {spec['max'] + 1}" in p for p in past))
        if kind == "sample":
            return
        foreign = sorted(ENTITY_KEYS - set(entry["keys"]) - {"kind"})
        if foreign:
            expect(f"a key the vocabulary does not give a {kind} is refused",
                   any(f"has no `{foreign[0]}`" in p for p in problems(render({**base, foreign[0]: 1}))))

    for kind, entry in vocab["entities"].items():
        expect(f"the slot target builds a {kind}", entry["built"])
        sample_of = (lambda item: toml_item("sample", {"replay": item["key"], "text": "t"})) \
            if kind == "replay" else (lambda item: "")
        judge_word(kind, entry, lambda item, tail=sample_of: head + dial + toml_item("entity", item) + tail(item))
    judge_word("sample", vocab["samples"], lambda item: head + dial + least_replay + toml_item("sample", item))
    expect("the least sample and the least replay are each other's",
           problems(head + dial + least_replay + least_sample) == [])
    endpoint_base = {"listen": {"role": "listen", "locator": "tcp/127.0.0.1:7500"},
                     "multicast": {"role": "multicast", "locator": "udp/224.0.0.224:7490"}}
    for role, base in endpoint_base.items():
        entry = vocab["endpoints"][role]
        base = {**base, **{k: s["min"] for k, s in entry["keys"].items() if s["value"] == "integer" and s["required"]}}
        expect(f"a {role} endpoint with the integers the vocabulary requires, at their least, is valid",
               problems(head + toml_item("endpoint", base)) == [])
        for key, spec in entry["keys"].items():
            if spec["value"] != "integer":
                continue
            at_max = problems(head + toml_item("endpoint", {**base, key: spec["max"]}))
            past = problems(head + toml_item("endpoint", {**base, key: spec["max"] + 1}))
            expect(f"a {role} endpoint's {key} at the vocabulary's bound is valid ({at_max})",
                   not any(f"{key} is" in p for p in at_max))
            expect(f"a {role} endpoint's {key} one past the bound is refused by name ({past})",
                   any(f"{key} is {spec['max'] + 1}" in p for p in past))
    # A commander as the vocabulary states it is what the validator holds (decision D12): its verbs
    # are the choices in the generator's order, each with its line, any of them alone is accepted and
    # a word outside them is refused by name, and each condition is refused, in the condition's own
    # words, by the declaration that breaks it and by nothing else.
    command = vocab["endpoints"]["commander"]
    verbs_spec = command["keys"]["verbs"]
    expect("the vocabulary's commander verbs are the ones the generator emits, in its order",
           command["built"] and verbs_spec["choices"] == list(COMMANDER_VERBS)
           and list(verbs_spec["means"]) == verbs_spec["choices"]
           and all(isinstance(line, str) and line for line in verbs_spec["means"].values()))
    expect("the vocabulary says `status` is granted, since it reveals the peers a node holds",
           "reveals which peers" in verbs_spec["means"]["status"])
    tls_dial = dial.replace("tcp/", "tls/")
    least_commander = {"role": "commander", "zid": "1f", "verbs": verbs_spec["choices"][0]}
    for verb in verbs_spec["choices"]:
        found = problems(head + tls_dial + toml_item("endpoint", {**least_commander, "verbs": verb}))
        expect(f"a commander of `{verb}` alone, a choice the vocabulary states, is valid ({found})", found == [])
    for odd in ("hold", "*", ""):
        found = problems(head + tls_dial + toml_item("endpoint", {**least_commander, "verbs": odd}))
        expect(f"a commander of {odd!r}, outside the vocabulary's choices, is refused by name ({found})",
               any(f"verbs is {odd!r}, not a comma-separated list of {', '.join(verbs_spec['choices'])}" in p
                   for p in found))
    breaking = {
        "secure_channel": head + dial + toml_item("endpoint", least_commander),
        "one_pair": head + tls_dial + toml_item("endpoint", least_commander) + toml_item("endpoint", least_commander),
        "no_locator": head + tls_dial + toml_item("endpoint", {**least_commander, "locator": "tls/10.0.0.9:7447"}),
    }
    expect("every condition the vocabulary states is broken once below, and none other",
           sorted(c["id"] for c in command["conditions"]) == sorted(breaking))
    for condition in command["conditions"]:
        found = problems(breaking[condition["id"]])
        expect(f"a commander that breaks `{condition['id']}` is refused in the vocabulary's words ({found})",
               found and all(condition["refusal"] in p for p in found))
        expect(f"`{condition['id']}` states what must hold", isinstance(condition["holds"], str) and condition["holds"])
        expect(f"the refusal of `{condition['id']}` is no other condition's",
               not any(other["refusal"] in p for other in command["conditions"] if other is not condition
                       for p in found))
    # A commander is decided by the verbs the image binds: the node is built with them exactly when
    # it names one, and its secure channel may be the listener a commander opens a session to.
    tls_listen = toml_item("endpoint", {"role": "listen", "locator": "tls/127.0.0.1:7500", "accepts": 1})
    commanding = wz_config.read_decl_toml(head + tls_listen + toml_item("endpoint", least_commander))
    expect("a commander of a node that only listens on `tls` is valid",
           problems(head + tls_listen + toml_item("endpoint", least_commander)) == [])
    expect("a node that names a commander is built with the verbs, and one that names none is not",
           "verbs" in features_of(commanding)
           and "verbs" not in features_of(wz_config.read_decl_toml(head + tls_listen)))
    expect("the generated file says the node binds the verbs, and one that names none does not",
           "pub const VERBS: bool = true;" in emit("n", commanding, sha)
           and "pub const VERBS: bool = false;" in emit("n", wz_config.read_decl_toml(head + tls_listen), sha))
    expect("a commander's verbs take a queryable and keys as long as the longest verb key",
           verb_queryables(commanding) == 1
           and verb_queryables(wz_config.read_decl_toml(head + tls_listen)) == 0
           and budgets(commanding, decl)["MAX_KEYEXPR_BYTES"] == VERB_KEY_BYTES == 109)
    short_keys = head + tls_listen + toml_item("endpoint", least_commander) + "\n[limits]\nMAX_KEYEXPR_BYTES = 64\n"
    expect("a commander's node that states keys too short for its verbs is refused, and says how long",
           any(f"up to {VERB_KEY_BYTES} bytes" in p for p in problems(short_keys)))
    # The control channel as the vocabulary states it is what the validator holds (decision D7): each
    # word is built where the image has its feature, the node is built with that feature exactly when
    # it names the word, and a word outside them is refused by name.
    control = vocab["control"]["words"]
    expect("the vocabulary's control words are the ones the validator reads, each built on slot",
           list(control) == list(CONTROL_WORDS) and all(entry["built"] for entry in control.values()))
    expect("the pipe states the lines it takes, their bytes, each stream and the error words",
           control["pipe"]["commands"] == list(CONTROL_COMMANDS)
           and control["pipe"]["errors"] == list(CONTROL_ERRORS)
           and all(isinstance(control["pipe"][k], str) and control["pipe"][k]
                   for k in ("stdin", "stdout", "stderr", "permits", "repeat")))
    line_bytes = re.search(r"pub const LINE_BYTES: usize = (\d+);",
                           (ROOT / CONTROL_LINE_SOURCE).read_text(encoding="utf-8"))
    expect(f"the bytes of a command line are {CONTROL_LINE_SOURCE}'s LINE_BYTES",
           line_bytes is not None and int(line_bytes[1]) == control["pipe"]["line_bytes"])
    piped = head + 'control = "pipe"\n' + dial
    expect(f"a node with a pipe is valid ({problems(piped)})", problems(piped) == [])
    expect("a node with a pipe is built with `control`, and one with none is not",
           "control" in features_of(wz_config.read_decl_toml(piped))
           and "control" not in features_of(wz_config.read_decl_toml(head + dial)))
    expect("the generated file says the node has a pipe, and one with none does not",
           "pub const CONTROL: bool = true;" in emit("n", wz_config.read_decl_toml(piped), sha)
           and "pub const CONTROL: bool = false;" in emit("n", wz_config.read_decl_toml(head + dial), sha))
    refuses("a control word that is none", head + 'control = "socket"\n' + dial,
            "control is 'socket', not one of pipe")
    expect("an image without the feature refuses the word, saying which feature it lacks",
           "no `control` feature" in (control_refusal({**TARGETS["slot"], "image": "deploy/mcu-noheap-probe"},
                                                      "pipe") or "")
           and control_refusal({**TARGETS["slot"], "control_features": {}}, "pipe")
           == "the target has no `pipe` channel")
    # A provisioned identity: its files are read at start, so the node asks for the filesystem, and
    # its zid is the one the certificate's key names. The vector's certificate was made with
    # OpenSSL and its SPKI digested by `openssl pkey -pubin -outform DER | sha256sum`
    # (da12c709...), an oracle that shares no code with `zid_of`.
    vector = ("-----BEGIN CERTIFICATE-----\n"
              "MIIBhjCCASugAwIBAgIUdAQiQTC/Pn8VvLxRjbCXC4tHs54wCgYIKoZIzj0EAwIw\n"
              "GDEWMBQGA1UEAwwNd3otemlkLXZlY3RvcjAeFw0yNjExMDUwNjMyMjlaFw0yNjEx\n"
              "MDYwNjMyMjlaMBgxFjAUBgNVBAMMDXd6LXppZC12ZWN0b3IwWTATBgcqhkjOPQIB\n"
              "BggqhkjOPQMBBwNCAAQ2WJdVQxtigaIm7d3uLzZQxxj3QHp3Y9B1POg+HghVO+Kh\n"
              "LpIMoEZwoIDBpdkFakLoJZHr24NHcQVkuTPslegRo1MwUTAdBgNVHQ4EFgQUbER9\n"
              "yyMlNvzKe9Br2oeL/qhXTr8wHwYDVR0jBBgwFoAUbER9yyMlNvzKe9Br2oeL/qhX\n"
              "Tr8wDwYDVR0TAQH/BAUwAwEB/zAKBggqhkjOPQQDAgNJADBGAiEA3cx2L4by1pfz\n"
              "LhCewY9lkCNTFkmSmZKux/EmL0dO3XICIQD8TWVTHN/8d7nWHIOOrA6Uxn1O1j2c\n"
              "C2Qqo3Asm4eoUA==\n"
              "-----END CERTIFICATE-----\n")
    vector_key = ("-----BEGIN PUBLIC KEY-----\n"
                  "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAENliXVUMbYoGiJu3d7i82UMcY90B6\n"
                  "d2PQdTzoPh4IVTvioS6SDKBGcKCAwaXZBWpC6CWR69uDR3EFZLkz7JXoEQ==\n"
                  "-----END PUBLIC KEY-----\n")
    expect("the zid of a certificate is the first 16 bytes of SHA-256 over its SPKI, spelled as zenoh does",
           hashlib.sha256(spki_of(vector)).hexdigest().startswith("da12c70926a3b068623e31cd39394809")
           and zid_of(vector) == "9483939cd313e6268b0a32609c712da")
    expect("a certificate and its public key name one zid", zid_of(vector_key) == zid_of(vector))
    try:
        zid_of("not a certificate")
        named = True
    except ValueError:
        named = False
    expect("text with no certificate names no zid", not named)
    expect("the vocabulary states the rule of the zid and the tool that computes it",
           vocab["identity"]["zid"] == IDENTITY_ZID and "--zid-of" in vocab["identity"]["zid_tool"]
           and sorted(vocab["identity"]["keys"]) == ["certificate", "private_key"])
    expect("the vocabulary states the command that makes an identity on the device, and that it "
           "overwrites nothing",
           "--make-identity <certificate> <private_key>" in vocab["identity"]["make"]
           and "nothing is ever overwritten" in vocab["identity"]["makes"]
           and "does not change its zid" in vocab["identity"]["makes"])
    provisioned_text = (head + tls_listen + toml_item("endpoint", least_commander)
                        + '\n[identity]\ncertificate = "/etc/wz/n.crt"\nprivate_key = "/etc/wz/n.key"\n')
    provisioned = wz_config.read_decl_toml(provisioned_text)
    expect("a node with a secure channel and a provisioned identity is valid", problems(provisioned_text) == [])
    expect("its generated file names the identity's files, and a node that names none makes its key",
           'pub const IDENTITY: Option<(&core::ffi::CStr, &core::ffi::CStr)> = '
           'Some((c"/etc/wz/n.crt", c"/etc/wz/n.key"));' in emit("n", provisioned, sha)
           and "= None;" in emit("n", commanding, sha))
    expect("a provisioned node reads its identity from the filesystem when it starts",
           "filesystem" in view_of("n", provisioned, sha, pathlib.Path("n.rs"), decl)["requires"]
           and "filesystem" not in view_of("n", commanding, sha, pathlib.Path("n.rs"), decl)["requires"])
    insecure = SAMPLE + '\n[identity]\ncertificate = "/etc/wz/n.crt"\nprivate_key = "/etc/wz/n.key"\n'
    expect("an identity on a node with no secure channel is refused",
           IDENTITY_REFUSED_INSECURE in problems(insecure))
    relative = provisioned_text.replace('"/etc/wz/n.key"', '"n.key"')
    expect("an identity file that is not an absolute path is refused, by the key",
           any(p.startswith("identity: private_key is 'n.key'") for p in problems(relative)))
    expect("an identity table with an unknown key is refused",
           any("`password` is not a key of [identity]" in p
               for p in problems(provisioned_text + 'password = "x"\n')))
    commanded_view = view_of("n", commanding, sha, pathlib.Path("n.rs"), decl)
    expect("a commander's node resolves for a build: a commander is no place and opens no socket",
           commanded_view["facilities"] == ["sockets-tcp"] and "verbs" in commanded_view["features"]
           and commanded_view["may_require"] == ["wall-clock"]
           and commanded_view["limits"]["WZ_LIMIT_MAX_KEYEXPR_BYTES"] == str(VERB_KEY_BYTES))
    expect("the image builds the feature a commander needs",
           TARGETS["slot"]["role_features"]["commander"] in image_features(TARGETS["slot"]))
    unbound = {**TARGETS["slot"], "role_features": {"commander": "no-such-feature"}}
    expect("a role whose feature the image lacks is not built, and says which feature",
           role_refusal(unbound, "commander") is not None
           and "`no-such-feature`" in role_refusal(unbound, "commander")
           and role_refusal(TARGETS["slot"], "commander") is None)
    expect("the vocabulary's listener schemes are the ones a listener is accepted over",
           vocab["endpoints"]["listen"]["schemes"] == ["tcp", "tls"]
           and problems(head + toml_item("endpoint", {"role": "listen", "locator": "tls/127.0.0.1:7500",
                                                      "accepts": 1})) == []
           and any("listener is not built" in p for p in problems(
               head + toml_item("endpoint", {"role": "listen", "locator": "udp/127.0.0.1:7500", "accepts": 1}))))
    expect("the vocabulary names the budgets and their values when a node states none",
           vocab["entities"]["queryable"]["count"]["limit"] == "MAX_QUERYABLES"
           and vocab["limits"]["MAX_QUERYABLES"] == vocab["entities"]["queryable"]["count"]["default"])

    # A declaration given as a file is the registry's twin: the same declaration copied out of the
    # registry resolves to the same node, its generated constants are the tracked file's bytes, and
    # it is identified by the digest of what was read.
    with tempfile.TemporaryDirectory(prefix="wz-node-file-") as work:
        outside = pathlib.Path(work) / "decl"
        build = pathlib.Path(work) / "build"
        outside.mkdir()
        build.mkdir()
        registered = resolve("slot-answerer", decl)
        copy = outside / "slot-answerer.toml"
        copy.write_bytes((NODES / "slot-answerer.toml").read_bytes())
        given = resolve_file(copy, decl, build)
        expect("a registered declaration given as a file resolves to the same node",
               {k: v for k, v in given.items() if k != "generated"}
               == {k: v for k, v in registered.items() if k != "generated"})
        expect("and generates the tracked file's bytes into the build's directory",
               given["generated"].parent == build
               and given["generated"].read_bytes() == registered["generated"].read_bytes())
        expect("the digest is of the bytes the package carries",
               given["declaration_sha256"] == hashlib.sha256(given["source"]).hexdigest())
        misnamed = outside / "other.toml"
        misnamed.write_bytes(copy.read_bytes())
        try:
            resolve_file(misnamed, decl, build)
        except ValueError as err:
            expect(f"a file whose name is not its node's id is refused ({err})", "the file is named" in str(err))
        else:
            expect("a file whose name is not its node's id is refused", False)
        broken = outside / "n.toml"
        broken.write_text("schema = 1\n[node\n")
        try:
            read_file(broken, decl)
        except ValueError as err:
            expect(f"a file that is not TOML is refused as such ({err})", "not a TOML declaration" in str(err))
        else:
            expect("a file that is not TOML is refused", False)

    # The C header of a node (--emit-c): what its session's config is, what it is refused, and the
    # plan read from a library's record without running it.
    session = c_session(wz_config.read_decl_toml(SAMPLE), decl)
    expect("a dialling node's C session is a client of its router",
           session["mode"] == "client" and session["connect"] == ["tcp/10.0.0.1:7447"]
           and session["listen"] is None and session["shape"] == (1, 0, 0, 0))
    expect("a limit of the session the node states is its document's",
           session["limits"] == {"MAX_QUERYABLES": 2}
           and json.loads(c_document(session)) == {"zext": {"version": 1, "limits": {"MAX_QUERYABLES": 2}}})
    expect("what the node declares is counted against the build's limits",
           ("QUERYABLES", 1, "MAX_QUERYABLES") in session["counts"]
           and ("DIALS", 1, "MAX_STATIC_CONNECT") in session["counts"])
    built_only = c_session(wz_config.read_decl_toml(SAMPLE + "MAX_KEYEXPR_BYTES = 300\n"), decl)
    expect("a limit only the build decides is no document's, and is held to the build's",
           "MAX_KEYEXPR_BYTES" not in built_only["limits"] and ("MAX_KEYEXPR_BYTES", 300) in built_only["stated"])
    expect("a node that states nothing a document carries has no document",
           c_document({"limits": {}, "policies": {}, "groups": []}) is None)

    def c_refuses(what: str, changed: dict, needle: str) -> None:
        try:
            c_session(changed, decl)
        except ValueError as err:
            expect(f"{what}: expected a refusal naming {needle!r}, got {err}", needle in str(err))
        else:
            expect(f"{what} is refused", False)

    def with_endpoint(endpoint: dict) -> dict:
        changed = wz_config.read_decl_toml(SAMPLE)
        changed["endpoint"].append(endpoint)
        return changed

    c_refuses("a peer held by its zid", with_endpoint({"role": "peer", "zid": "ab", "locator": "tls/10.0.0.2:7447"}),
              "endpoint peer")
    c_refuses("a commander", with_endpoint({"role": "commander", "zid": "ab", "verbs": "status"}),
              "endpoint commander")
    c_refuses("a group's ttl", with_endpoint({"role": "multicast", "locator": "udp/224.0.0.224:7490",
                                              "members": 4, "ttl": 2}), "ttl")
    piped = wz_config.read_decl_toml(SAMPLE)
    piped["node"]["control"] = "pipe"
    c_refuses("a control channel", piped, "[node] control")
    provisioned = wz_config.read_decl_toml(SAMPLE)
    provisioned["identity"] = {"certificate": "/c.pem", "private_key": "/k.pem"}
    c_refuses("an identity by its files", provisioned, "identity")
    crowded = wz_config.read_decl_toml(SAMPLE)
    crowded["entity"] += [{"kind": "queryable", "key": f"lab/doc/{c}", "document_bytes": 8} for c in "bc"]
    c_refuses("more queryables than the node states", crowded, "MAX_QUERYABLES 2")
    listener = c_session(with_endpoint({"role": "listen", "locator": "tcp/0.0.0.0:7448", "accepts": 2}), decl)
    expect("a node that listens is a peer on its port, its accepts held to the build's faces",
           listener["mode"] == "peer" and listener["listen"] == "tcp/0.0.0.0:7448"
           and listener["shape"] == (1, 1, 0, 0) and ("ACCEPTS", 2, "MAX_FACES") in listener["counts"])
    udp_listener = c_session(with_endpoint({"role": "listen", "locator": "udp/0.0.0.0:7448", "accepts": 2}), decl)
    expect("a udp port is told from the others a node listens on", udp_listener["shape"] == (1, 1, 1, 0))
    listening = with_endpoint({"role": "listen", "locator": "tcp/0.0.0.0:7448", "accepts": 2})
    listening["endpoint"].append({"role": "multicast", "locator": "udp/224.0.0.224:7490", "members": 4})
    both = c_session(listening, decl)
    expect("a node that listens on a port and joins a group listens on the port by the key and joins "
           "the group as a row of its document, with the members it states",
           both["mode"] == "peer" and both["listen"] == "tcp/0.0.0.0:7448"
           and both["groups"] == [{"endpoint": "udp/224.0.0.224:7490", "members": 4}]
           and both["shape"] == (1, 1, 0, 1)
           and json.loads(c_document(both))["zext"]["groups"] == both["groups"])
    grouped = c_session(with_endpoint({"role": "multicast", "locator": "udp/224.0.0.224:7490", "members": 4}),
                        decl)
    expect("a node that only joins a group joins it by the listen key, and its document states no row",
           grouped["listen"] == "udp/224.0.0.224:7490" and grouped["groups"] == []
           and "groups" not in json.loads(c_document(grouped))["zext"])
    paced = wz_config.read_decl_toml(SAMPLE)
    paced["endpoint"][0]["sn_resolution"] = "bits-16"
    paced["endpoint"].append({"role": "multicast", "locator": "udp/224.0.0.224:7490", "members": 4,
                              "keep_alive": 6})
    # A group carries no queryable, which the sample declares: the node keeps the rest.
    paced["entity"] = [e for e in paced["entity"] if e["kind"] != "queryable"]
    expect("the width of a link and a group's keepalives are refused by the image with why, and are "
           "the C session's",
           any("`sn_resolution` is not built by the slot image" in p for p in validate("n", paced, decl))
           and any("`keep_alive` is not built by the slot image" in p for p in validate("n", paced, decl))
           and validate("n", paced, decl, image=False) == [])
    linked = c_session(paced, decl)
    expect("each endpoint that states its link's own is a link the C session states, and the others are not",
           linked["links"] == [{"endpoint": "tcp/10.0.0.1:7447", "sn_resolution": "bits-16", "keep_alive": None},
                               {"endpoint": "udp/224.0.0.224:7490", "sn_resolution": None, "keep_alive": 6}]
           and session["links"] == [])
    paced["endpoint"][0]["sn_resolution"] = "session"
    expect("a link that states the session's width is no link of its own",
           [link["endpoint"] for link in c_session(paced, decl)["links"]] == ["udp/224.0.0.224:7490"])
    paced["endpoint"][0]["sn_resolution"] = "bits-16"
    stated = link_settings(linked["links"][0])
    counted = link_settings(linked["links"][1])
    layout, word = link_settings_layout(), ctypes.sizeof(ctypes.c_size_t)
    width_at, count_at = layout["sn_resolution"], layout["group_keep_alive"]
    expect("a link's settings are zext_link_settings_t's bytes: its size, the width's code, a group's "
           "keepalives, and zero for the session's",
           {at for at, byte in enumerate(bytes(stated)) if byte and at >= word} == {width_at}
           and bytes(stated)[width_at] == 2
           and int.from_bytes(bytes(stated)[:word], sys.byteorder) == len(stated) == layout["size"]
           and {at for at, byte in enumerate(bytes(counted)) if byte and at >= word}
           <= set(range(count_at, count_at + 4))
           and int.from_bytes(bytes(counted)[count_at:count_at + 4], sys.byteorder) == 6)
    unknown_width = wz_config.read_decl_toml(SAMPLE)
    unknown_width["endpoint"][0]["sn_resolution"] = "bits-12"
    dial_keep_alive = wz_config.read_decl_toml(SAMPLE)
    dial_keep_alive["endpoint"][0]["keep_alive"] = 3
    expect("a width no policy value names and a dial's keepalives are refused for the C session too",
           any("not one of session, bits-8, bits-16, bits-32, bits-64" in p
               for p in validate("n", unknown_width, decl, image=False))
           and any("only a `multicast` endpoint has `keep_alive`" in p
                   for p in validate("n", dial_keep_alive, decl, image=False)))

    # The header: the config, the assertions and the storage of the plan it is given.
    given = {"violations": [], "violation_count": 0,
             "session": {"bytes": 90, "align": 16, "region_bytes": 170}, "pools": {"bytes": 4096, "align": 16}}
    header = emit_c("n", session, given, sha, ("library", "libwz.so", "1" * 64))
    expect("the header states the config the program inserts",
           '#define WZ_NODE_N_CONNECT_0 "tcp/10.0.0.1:7447"' in header
           and '#define WZ_NODE_N_MODE "client"' in header
           and "#define WZ_NODE_N_DOCUMENT " in header)
    expect("and holds what the node declares to the build",
           "_Static_assert(WZ_NODE_N_QUERYABLES <= ZEXT_LIMIT_MAX_QUERYABLES," in header
           and "_Static_assert(2 <= ZEXT_LIMIT_MAX_QUERYABLES," in header)
    expect("its sizes are the plan's and its storage the region the plan asks",
           "#define WZ_NODE_N_SESSION_BYTES 90" in header and "#define WZ_NODE_N_OBJECT_POOL_BYTES 4096" in header
           and "#define WZ_NODE_N_SESSION_REGION_BYTES 170" in header
           and "static _Alignas(WZ_NODE_N_SESSION_ALIGN) unsigned char "
               "wz_node_n_session_region[WZ_NODE_N_SESSION_REGION_BYTES];" in header)
    unplaced = emit_c("n", session, {**given, "session": {"bytes": 90, "align": 8, "region_bytes": 0}}, sha,
                      ("library", "libwz.so", "1" * 64))
    expect("a library that takes no region has no storage in the header",
           "REGION_BYTES" not in unplaced and "_DEFINE)" not in unplaced)
    expect("a header under a record holds a stated limit to the build's own value",
           "_Static_assert(2 == ZEXT_LIMIT_MAX_QUERYABLES,"
           in emit_c("n", session, given, sha, ("record", "libwz.a", "1" * 64)))
    expect("a string is a C literal of its bytes", c_string('a"\\?\xe9') == '"a\\042\\134\\077\\303\\251"')
    closed_c = emit_c("n", c_session(wz_config.read_decl_toml(closed), decl), given, sha,
                      ("library", "libwz.so", "1" * 64))
    expect("a closed node's header carries its key set, refused by a build without one",
           "#error \"the node states a closed key set" in closed_c
           and "static const zext_key_set_entity_t wz_node_n_key_entities[1] = {" in closed_c
           and "{.key = 0u, .kind = ZEXT_ENTITY_QUERYABLE}," in closed_c and '"lab/doc/a";' in closed_c)
    linked_c = emit_c("n", linked, given, sha, ("library", "libwz.so", "1" * 64))
    expect("a header states each link's settings beside its endpoint, in one order, and none for a node "
           "that states none",
           "#define WZ_NODE_N_LINK_COUNT 2" in linked_c
           and '#define WZ_NODE_N_LINK_ENDPOINTS {"tcp/10.0.0.1:7447", "udp/224.0.0.224:7490"}' in linked_c
           and "#define WZ_NODE_N_LINK_SETTINGS {{.struct_size = sizeof(zext_link_settings_t), "
               ".sn_resolution = ZEXT_SN_RESOLUTION_BITS_16}, {.struct_size = sizeof(zext_link_settings_t), "
               ".group_keep_alive = 6u}}" in linked_c
           and "LINK_" not in emit_c("n", session, given, sha, ("library", "libwz.so", "1" * 64)))

    # The declaration and the program that prove the header (docs/design/node-c-header.md section 3).
    proof = ROOT / "crates/wz-capi-pico/tests/c"
    proof_id, proof_data, proof_sha = declared(str(proof / "pico-node.toml"), decl)
    proof_header = emit_c(proof_id, c_session(proof_data, decl), given, proof_sha, ("library", "libwz.so", "1" * 64))
    # The proof's node with a link of its own: what its header adds is what the program's block of
    # the link settings names, though the proof's library is not asked to open it.
    linked_proof = json.loads(json.dumps(proof_data))
    next(ep for ep in linked_proof["endpoint"] if ep["role"] == "dial")["sn_resolution"] = "bits-16"
    linked_header = emit_c(proof_id, c_session(linked_proof, decl), given, proof_sha,
                           ("library", "libwz.so", "1" * 64))
    defined = set(re.findall(r"^#define (WZ_NODE_PICO_NODE_\w+)|\b(wz_node_pico_node_\w+)\[",
                             proof_header + linked_header, re.M))
    defined = {name for pair in defined for name in pair if name}
    proof_c = (proof / "pico_node_header.c").read_text(encoding="utf-8")
    optional = set(re.findall(r"^#ifdef (\w+)", proof_c, re.M)) | {"WZ_NODE_PICO_NODE_DEFINE"}
    expect("the program of the proof uses what the header defines",
           "WZ_NODE_PICO_NODE_SESSION_REGION_BYTES" in defined
           and not set(re.findall(r"\bwz_node_pico_node_\w+", proof_c, re.I)) - defined - optional)

    # The plan door's report, through the structs the library writes.
    report = _Plan(struct_size=ctypes.sizeof(_Plan), session_bytes=90, session_align=8, region_bytes=170,
                   region_align=16, object_pool_bytes=4096, violations=PLAN_VIOLATIONS + 1)
    report.violation[0].limit, report.violation[0].stated, report.violation[0].bound = b"MAX_STATIC_CONNECT", 9, 8
    read = plan_of_struct(report)
    expect("a report reads its sizes and its violations by id",
           read["session"] == given["session"] and read["pools"] == given["pools"]
           and read["violations"][0] == ("MAX_STATIC_CONNECT", 9, 8)
           and read["violation_count"] == PLAN_VIOLATIONS + 1)
    report.region_bytes = 0
    expect("a session no region holds is on its block's own alignment",
           plan_of_struct(report)["session"] == {"bytes": 90, "align": 8, "region_bytes": 0})
    try:
        held_plan(read)
    except ValueError as err:
        expect(f"a plan with a violation is refused ({err})",
               "MAX_STATIC_CONNECT stated 9 past 8" in str(err) and "and 1 more" in str(err))
    else:
        expect("a plan with a violation is refused", False)
    expect("a plan with none is held", held_plan(given) is given)
    memory_h = (ROOT / wz_config.ZEXT_INCLUDE / "zext/memory.h").read_text(encoding="utf-8")
    struct_text = memory_h[memory_h.index("typedef struct zext_config_plan_t {"):memory_h.index("} zext_config_plan_t;")]
    expect("the struct is memory.h's, its members in their order",
           f"#define ZEXT_CONFIG_PLAN_VIOLATIONS ((size_t){PLAN_VIOLATIONS})" in memory_h
           and f"#define ZEXT_LIMIT_ID_BYTES ((size_t){PLAN_LIMIT_BYTES})" in memory_h
           and re.findall(r"^  (?:size_t|zext_limit_violation_t) (\w+)", struct_text, re.M)
           == [name for name, _ in _Plan._fields_])
    record_rs = (ROOT / "crates/wz-capi-pico/src/config_plan/record.rs").read_text(encoding="utf-8")
    expect("the record's layout is record.rs's",
           f"const VERSION: u64 = {PLAN_RECORD_VERSION};" in record_rs
           and f"const ROW: usize = {PLAN_RECORD_ROW};" in record_rs
           and f"const ROWS: usize = 1 + {PLAN_RECORD_ENTRIES};" in record_rs)

    # The record of a library built for another target, read from its objects.
    def record_bytes(order: str, pointer: int, entries: list, magic: bytes = PLAN_RECORD_MAGIC) -> bytes:
        words = [PLAN_RECORD_VERSION, pointer, 4096, 16, 1, len(entries), 0, 0]
        for entry in entries + [(0,) * 8] * (PLAN_RECORD_ENTRIES - len(entries)):
            words += entry
        return magic + struct.pack(order + f"{len(words)}Q", *words)

    def elf_of(sections: dict, wide: bool = True, big: bool = False) -> bytes:
        order = ">" if big else "<"
        names = ["", *sections, ".shstrtab"]
        strtab, at_name = b"", {}
        for section in names:
            at_name[section] = len(strtab)
            strtab += section.encode() + b"\0"
        ehsize, shentsize = (64, 64) if wide else (52, 40)
        body, places = bytearray(ehsize), {}
        for section, content in [*sections.items(), (".shstrtab", strtab)]:
            body += bytes(-len(body) % 8)
            places[section] = (len(body), len(content))
            body += content
        body += bytes(-len(body) % 8)
        shoff = len(body)
        for section in names:
            offset, size = places.get(section, (0, 0))
            kind = 0 if not section else 3 if section == ".shstrtab" else 1
            body += struct.pack(order + ("IIQQQQIIQQ" if wide else "IIIIIIIIII"),
                                at_name[section], kind, 0, 0, offset, size, 0, 0, 1, 0)
        head = b"\x7fELF" + bytes([2 if wide else 1, 2 if big else 1, 1]) + bytes(9)
        head += struct.pack(order + "HHI", 1, 0, 1)
        head += struct.pack(order + ("QQQIHHHHHH" if wide else "IIIIHHHHHH"),
                            0, 0, shoff, 0, ehsize, 0, 0, shentsize, len(names), len(names) - 1)
        body[:ehsize] = head
        return bytes(body)

    def archive_of(members: list) -> bytes:
        long_names = b"".join(name.encode() + b"/\n" for name, _ in members if len(name) > 15)
        parts = [("//", long_names)] if long_names else []
        at = 0
        for name, body in members:
            if len(name) > 15:
                parts.append((f"/{at}", body))
                at += len(name) + 2
            else:
                parts.append((name + "/", body))
        out = b"!<arch>\n"
        for ref, body in parts:
            out += f"{ref:<16}{0:<12}{0:<6}{0:<6}{644:<8}{len(body):<10}".encode() + b"\x60\n" + body
            out += bytes(len(body) & 1)
        return out

    regions = [(1, 8, 0, 0, 0, 7, 16, 9), (0, 0, 1, 0, 0, 5, 16, 6), (0, 8, 0, 0, 0, 1000, 16, 1100),
               (0, 8, 1, 1, 0, 3000, 16, 3100), (0, 8, 1, 0, 0, 2000, 16, 2100), (0, 8, 1, 0, 1, 0, 0, 0)]
    rlib = archive_of([("lib.rmeta", b"rust metadata"),
                       ("wz_capi_pico-0123456789abcdef.wz_capi_pico.1a2b3c-cgu.0.rcgu.o",
                        elf_of({".text": b"\0" * 5, PLAN_RECORD_SECTION: record_bytes("<", 8, regions)}))])
    record = file_plan_record(rlib)
    expect("the record is read from the archive member that carries it",
           record["pools"] == {"bytes": 4096, "align": 16} and len(record["entries"]) == len(regions)
           and record["entries"][1]["listens"] == 1)
    expect("a dialling node takes the first region over the host's links that admits it",
           record_plan(record, session)
           == {"violations": [], "violation_count": 0, "pools": {"bytes": 4096, "align": 16},
               "session": {"bytes": 1000, "align": 16, "region_bytes": 1100}})
    expect("a listening node takes the region laid out for a listener that dials, by the port's protocol",
           record_plan(record, listener)["session"]["bytes"] == 2000
           and record_plan(record, udp_listener)["session"]["bytes"] == 3000)
    expect("a node that only listens takes no region whose sessions dial",
           record_plan(record, {**listener, "shape": (0, 1, 0, 0)})["session"]["bytes"] == 5)
    narrow = file_plan_record(elf_of({PLAN_RECORD_SECTION: record_bytes(">", 4, regions[2:3])}, wide=False, big=True))
    expect("a 32-bit big-endian image's record is read in its own order",
           narrow["entries"][0]["region_bytes"] == 1100)

    def record_refuses(what: str, blob: bytes, needle: str, node: dict | None = None) -> None:
        try:
            record_plan(file_plan_record(blob), node or session)
        except ValueError as err:
            expect(f"{what}: expected a refusal naming {needle!r}, got {err}", needle in str(err))
        else:
            expect(f"{what} is refused", False)

    record_refuses("a shape the build lays no region out for", rlib, "the build lays out none",
                   {**listener, "shape": (1, 1, 0, 1)})
    record_refuses("a group no region joins", rlib, "joins 1",
                   c_session(wz_config.read_decl_toml((NODES / "slot-group.toml").read_text(encoding="utf-8")), decl))
    record_refuses("a record whose pointer width is not its file's",
                   elf_of({PLAN_RECORD_SECTION: record_bytes("<", 8, regions)}, wide=False), "pointers of 8 bytes")
    record_refuses("a section without the magic",
                   elf_of({PLAN_RECORD_SECTION: record_bytes("<", 8, regions, b"NOTPLAN\0")}), "magic")
    record_refuses("an image without a record", elf_of({".text": b"\0"}), "no .wz_plan_record")
    record_refuses("objects whose records differ",
                   archive_of([("a.o", elf_of({PLAN_RECORD_SECTION: record_bytes("<", 8, regions)})),
                               ("b.o", elf_of({PLAN_RECORD_SECTION: record_bytes("<", 8, regions[1:])}))]),
                   "differ")
    record_refuses("a thin archive", b"!<thin>\n", "thin archive")
    record_refuses("a file that is no object", b"not an object", "neither an ELF file")
    # The storage of a config handed to a loaded library: the size of z_owned_config_t that the
    # frozen ABI baselines of the library's target state, the target read from its header.
    def elf_head(machine: int, wide: bool = True) -> bytes:
        return (b"\x7fELF" + bytes([2 if wide else 1, 1, 1]) + bytes(9) + struct.pack("<HH", 3, machine)
                + bytes(64 - 20))

    def pe_head(machine: int) -> bytes:
        head = bytearray(0x40)
        head[:2] = b"MZ"
        head[0x3C:0x40] = struct.pack("<I", 0x40)
        return bytes(head) + b"PE\0\0" + struct.pack("<H", machine)

    expect("a library's target is read from its header",
           library_target(elf_head(62)) == "x86_64-linux-gnu" and library_target(elf_head(183)) == "aarch64-linux-gnu"
           and library_target(pe_head(0x8664)) == "x86_64-windows" and library_target(pe_head(0x14C)) == "x86-windows")
    for what, blob in (("a 32-bit ELF", elf_head(40, wide=False)), ("an ELF of another machine", elf_head(40)),
                       ("a PE of another machine", pe_head(0xAA64)), ("no library", b"not a library")):
        try:
            library_target(blob)
        except ValueError as err:
            expect(f"{what} is refused as no baseline's ({err})", "no ABI baseline states" in str(err))
        else:
            expect(f"{what} is refused", False)
    expect("the baselines of a target state one size of z_owned_config_t",
           owned_config_bytes("x86_64-linux-gnu") == 32 and owned_config_bytes("x86_64-windows") == 32)
    with tempfile.TemporaryDirectory(prefix="wz-node-abi-") as work:
        for preset, size in (("a", 32), ("b", 48)):
            (pathlib.Path(work) / f"{preset}--t.json").write_text(json.dumps(
                {"types": {"struct <z_owned_config_t>": f"struct <z_owned_config_t> size={size} {{_val@0:x}}"}}))
        for target, needle in (("t", "different sizes"), ("u", "no ABI baseline of u")):
            try:
                owned_config_bytes(target, pathlib.Path(work))
            except ValueError as err:
                expect(f"a size the baselines do not state as one is refused ({err})", needle in str(err))
            else:
                expect(f"the baselines of {target} are refused", False)
    with tempfile.TemporaryDirectory(prefix="wz-node-c-") as work:
        unloadable = pathlib.Path(work) / "libwz.so"
        for blob, needle in ((b"not a library", "neither an ELF nor a PE"), (elf_head(62), "cannot be loaded")):
            unloadable.write_bytes(blob)
            try:
                library_plan(unloadable, session)
            except ValueError as err:
                expect(f"a library this host cannot plan with is refused ({err})", needle in str(err))
            else:
                expect("a library this host cannot load is refused", False)
    print("wz-node: selftest OK")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--selftest"]:
        try:
            return _selftest()
        except AssertionError as err:
            print(f"wz-node: FAIL -- {err}", file=sys.stderr)
            return 1
    decl = wz_config.load_decl()
    if argv == ["--check"]:
        return check(decl)
    if argv == ["--write"]:
        return write(decl)
    if len(argv) == 2 and argv[0] == "--validate":
        try:
            name, data, blob = read_file(pathlib.Path(argv[1]), decl)
        except (ValueError, OSError) as err:
            print(f"wz-node: REFUSED -- {err}", file=sys.stderr)
            return 1
        print(f"wz-node: {name} is a valid {data['node']['target']} node (declaration "
              f"{hashlib.sha256(blob).hexdigest()})")
        return 0
    if len(argv) == 2 and argv[0] == "--zid-of":
        try:
            print(zid_of(pathlib.Path(argv[1]).read_text(encoding="utf-8")))
        except (ValueError, OSError, IndexError) as err:
            print(f"wz-node: REFUSED -- {argv[1]}: {err}", file=sys.stderr)
            return 1
        return 0
    if len(argv) == 2 and argv[0] == "--vocabulary":
        if argv[1] not in TARGETS:
            print(f"wz-node: no target `{argv[1]}` (known: {', '.join(sorted(TARGETS))})", file=sys.stderr)
            return 2
        print(json.dumps(vocabulary(argv[1], decl), indent=2))
        return 0
    if len(argv) == 2 and argv[0] in ("--emit", "--env"):
        try:
            data = load(argv[1], decl)
        except (ValueError, OSError) as err:
            print(f"wz-node: REFUSED -- {err}", file=sys.stderr)
            return 1
        print(
            emit(argv[1], data, digest(argv[1]))
            if argv[0] == "--emit"
            else "\n".join(env_lines(data, decl) + policy_lines(data, decl))
        )
        return 0
    if len(argv) == 4 and argv[0] == "--emit-c" and argv[2] in ("--library", "--record"):
        planned = pathlib.Path(argv[3])
        try:
            name, data, sha = declared(argv[1], decl)
            session = c_session(data, decl)
            blob = planned.read_bytes()
            if argv[2] == "--library":
                plan = library_plan(planned, session)
            else:
                plan = record_plan(file_plan_record(blob), session)
        except (ValueError, OSError) as err:
            print(f"wz-node: REFUSED -- {err}", file=sys.stderr)
            return 1
        source = (argv[2].removeprefix("--"), planned.name, hashlib.sha256(blob).hexdigest())
        print(emit_c(name, session, plan, sha, source), end="")
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    import tool_memory

    tool_memory.hold(__file__)
    sys.exit(main(sys.argv[1:]))
