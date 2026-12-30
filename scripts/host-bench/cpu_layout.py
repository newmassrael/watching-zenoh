#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""The CPUs each role of a host measurement runs on, derived from the host's topology: the one rule the
runners of scripts/host-bench and scripts/pico-compare.sh ask (docs/design/measurement-cpu-layout.md).

    cpu_layout.py PLAN ROLE[:LABEL]=[CPUS] ... [--fanout ROLE=SUBSCRIBERS]
        the layout of PLAN (PLANS: pair, routed) for the roles named, one a position of the plan, in its
        order; with --fanout, ROLE holds that many subscribers of a fan-out and is given CPUs in proportion
        (fanout_floor). A role whose CPUS are given is held to them once they pass the checks (a CPU list, online, one
        this process may run on, off the system's and the harness's core, sharing no CPU and no physical core
        with another role); a role whose CPUS are empty is derived. LABEL names the variable or flag the CPUS
        came from, for the refusal. Prints three lines: the CPU list of each role and then of the harness,
        space separated; how they were chosen; the layout's record as one line of JSON. Exit 2 with the reason
        when a role is refused or no tier of the plan fits this host
    cpu_layout.py show
        this host's topology, core by core, and the layout each plan derives for its default roles
    cpu_layout.py idle [SECONDS] [PLAN]
        each CPU's busy share over SECONDS (default 5), core by core, the layout PLAN (default pair) derives,
        and, when a CPU of it was busier than nodrop.FOREIGN_LIMIT, the layout the same rule derives with
        the busy CPUs' cores left out, as the words of a layout given by hand
    cpu_layout.py --selftest
        the rule over made-up /sys trees, the checks of a given layout and the comparison of two records

THE RULE. The core of CPU 0 is left to the system and to the harness (the runner itself): no measured role
takes it. A measured role is given whole physical cores, so no two roles share one. A plan is a list of
tiers, each the cores of every role, the largest first; the first tier that fits is taken. The candidate
cores (those this process may run on in full, apart from the system's, the harness's and every core a
given role touches) are ordered by class (higher capacity, performance before efficiency cores, more
threads), then last-level cache, then package, then lowest CPU; for each tier each NUMA node is tried
alone, lowest first, then the host as a whole, and the roles take consecutive cores in the plan's order, a
role of fewer than MIN_ROLE_CPUS CPUs (one core of one thread) taking the next core too.
The same topology, affinity and plan give the same layout.

A FLOOR is what one measurement asks of a role beyond its plan's tiers: the fewest CPUs the role is given,
in whole cores, in every tier, with the reason. A fan-out's subscribers' side is given CPUs in proportion to
its subscribers (fanout_floor); a host on which no tier holds the floor is refused for that measurement,
and a role given by hand with fewer CPUs than its floor is refused too.

THE RECORD (`Layout.record`) is what a reading carries; `comparable` says whether two records are one
placement, and `recorded` reads the record of a reading made before there was one.
"""

from __future__ import annotations

import json
import math
import os
import pathlib
import re
import sys
import tempfile
import time
from dataclasses import dataclass, field
from fractions import Fraction

SCHEMA = "wz-cpu-layout/1"
#: The CPU whose physical core is left to the system: interrupts, timers and the kernel's housekeeping
#: threads land there, and a role pinned beside them would measure them.
SYSTEM_CPU = 0
#: Each plan's tiers: the whole cores of each role, by position, the largest first. Two cores a side where
#: the host has them, because zenoh-c and zenoh run several threads a process and one SMT pair would bind
#: them where it binds pico's one; the routed plan's router side reaches the eight cores the AP matrix's
#: core-scaling cells ask.
PLANS: dict[str, tuple[tuple[int, ...], ...]] = {
    "pair": ((2, 2), (1, 1)),
    "routed": ((2, 2, 8), (2, 2, 4), (1, 1, 3), (1, 1, 2), (1, 1, 1)),
}
#: The fewest CPUs a derived role is given: a role of one core of one thread (a host without SMT) is given
#: cores until it has this many, since a process held to a single CPU measured a 2 ms scheduler tick in both
#: libraries.
MIN_ROLE_CPUS = 2
#: The share of a side's CPUs over a stream's window at which that side, not the one the stream's figure reads,
#: bounded the stream (ap_matrix.harness_bound); a side the rule sizes for a load is sized to stay under it.
SIDE_SATURATED = Fraction(9, 10)
#: The CPU one subscriber of a fan-out takes at the least, every subscriber taking the whole stream: sixteen
#: of them held the two CPUs of one two-thread core at 100% over the window, in both arms (the AP matrix's
#: router/fanout/r1/16 on a four-core host, 2026-12-09), so each took 2/16 of a CPU or more. A lower bound,
#: since a saturated side says only that it wanted more: a side sized by it can still saturate, which the
#: runner's check catches and the side's recorded share then raises.
SUBSCRIBER_CPU = Fraction(2, 16)
#: The role names `show` and `idle` give each plan's positions.
DEFAULT_ROLES = {"pair": ("client", "server"), "routed": ("client", "server", "router")}
#: What a reading made before the record is read as (`recorded`).
LEGACY_SAID = {
    "flags": "LEGACY: the reading predates the layout record; its CPUs are its recorded flags', its cores unknown",
    "fixed-default": "LEGACY: the reading predates the layout record and names no CPUs; read as its runner's old "
                     "fixed default",
}
#: The rank of a hybrid CPU's PMU: performance cores first.
PMU_RANK = {"cpu_core": 0, "cpu_atom": 2}


class Refused(Exception):
    """A layout that cannot be given: the sentence says why."""


@dataclass(frozen=True)
class Floor:
    """The fewest CPUs one measurement asks of a role beyond its plan's tiers, and why it asks them."""

    cpus: int
    why: str


def fanout_cpus(subscribers: int) -> int:
    """The fewest CPUs of a fan-out's subscribers' side not already known to saturate it: more than
    `subscribers` times SUBSCRIBER_CPU over SIDE_SATURATED. ValueError for no subscriber."""
    if subscribers < 1:
        raise ValueError(f"a fan-out has one subscriber at the least, not {subscribers}")
    return math.floor(subscribers * SUBSCRIBER_CPU / SIDE_SATURATED) + 1


def fanout_floor(subscribers: int) -> Floor:
    """The floor of the side that holds a fan-out's `subscribers` (fanout_cpus)."""
    return Floor(fanout_cpus(subscribers),
                 f"a fan-out to {subscribers} subscriber{'' if subscribers == 1 else 's'}, each taking "
                 f"{SUBSCRIBER_CPU} of a CPU at the least, under {float(SIDE_SATURATED) * 100:.0f}% of the side")


def cpu_list(spec: str) -> list[int]:
    """`6,7` or `6-9,12` as the CPUs they name, in the order named; ValueError for anything else."""
    out: list[int] = []
    for part in spec.split(","):
        part = part.strip()
        if not part:
            continue
        if "-" in part:
            low, high = (int(x) for x in part.split("-"))
            if low > high:
                raise ValueError(f"{part} is an empty range")
            out.extend(range(low, high + 1))
        else:
            out.append(int(part))
    return out


def cpu_spec(cpus) -> str:
    """The CPUs as the shortest list `cpu_list` reads back: ranges of three or more, the rest by comma."""
    ordered = sorted(set(cpus))
    parts: list[str] = []
    i = 0
    while i < len(ordered):
        j = i
        while j + 1 < len(ordered) and ordered[j + 1] == ordered[j] + 1:
            j += 1
        if j - i >= 2:
            parts.append(f"{ordered[i]}-{ordered[j]}")
        else:
            parts.extend(str(c) for c in ordered[i:j + 1])
        i = j + 1
    return ",".join(parts)


# -- the topology --------------------------------------------------------------------------------------------

@dataclass(frozen=True)
class Core:
    """One physical core: its online CPUs, lowest first, and where it sits."""

    cpus: tuple[int, ...]
    package: int
    node: int
    #: The lowest CPU of the last-level cache this core shares, -1 when sysfs gives none.
    llc: int
    capacity: int | None
    pmu: str | None

    @property
    def first(self) -> int:
        return self.cpus[0]

    def kind(self) -> str:
        if self.capacity is not None:
            return f"capacity-{self.capacity}"
        return self.pmu or "uniform"

    def rank(self) -> tuple:
        return (-(self.capacity or 0), PMU_RANK.get(self.pmu or "", 1), -len(self.cpus))


@dataclass(frozen=True)
class Topology:
    """The online cores of a host, by their lowest CPU, and the CPUs this process may run on."""

    cores: tuple[Core, ...]
    allowed: frozenset[int]
    model: str

    def core_of(self, cpu: int) -> Core | None:
        for core in self.cores:
            if cpu in core.cpus:
                return core
        return None

    @property
    def online(self) -> list[int]:
        return sorted(cpu for core in self.cores for cpu in core.cpus)

    def summary(self) -> dict:
        threads: dict[str, int] = {}
        classes: dict[str, int] = {}
        for core in self.cores:
            threads[str(len(core.cpus))] = threads.get(str(len(core.cpus)), 0) + 1
            classes[core.kind()] = classes.get(core.kind(), 0) + 1
        return {"online": cpu_spec(self.online), "allowed": cpu_spec(set(self.online) & self.allowed),
                "cores": len(self.cores), "threads_per_core": threads,
                "packages": len({core.package for core in self.cores}),
                "nodes": len({core.node for core in self.cores}),
                "llc_groups": len({core.llc for core in self.cores}), "classes": classes, "model": self.model}


def read_text(path: pathlib.Path) -> str | None:
    try:
        return path.read_text(encoding="ascii", errors="replace").strip()
    except OSError:
        return None


def read_int(path: pathlib.Path) -> int | None:
    text = read_text(path)
    try:
        return int(text) if text is not None else None
    except ValueError:
        return None


def read_cpus(path: pathlib.Path) -> list[int] | None:
    text = read_text(path)
    try:
        return cpu_list(text) if text else None
    except ValueError:
        return None


def last_level_cache(directory: pathlib.Path) -> int:
    """The lowest CPU of the highest-level data or unified cache a CPU's sysfs directory lists, -1 when none."""
    best: tuple[int, int] | None = None
    for index in sorted(directory.glob("cache/index[0-9]*")):
        level = read_int(index / "level")
        shared = read_cpus(index / "shared_cpu_list")
        if level is None or not shared or read_text(index / "type") == "Instruction":
            continue
        if best is None or level > best[0]:
            best = (level, min(shared))
    return -1 if best is None else best[1]


def model_name(cpuinfo: pathlib.Path) -> str:
    text = read_text(cpuinfo) or ""
    found = re.search(r"^model name\s*:\s*(.*)$", text, re.M)
    return found.group(1).strip() if found else "unknown"


def read_topology(sys_root: str | os.PathLike = "/sys", allowed: set[int] | None = None,
                  cpuinfo: str | os.PathLike = "/proc/cpuinfo") -> Topology:
    """The host's cores from sysfs under `sys_root`: each online CPU's core (`core_cpus_list`, else
    `thread_siblings_list`, else its package and core id), NUMA node, last-level cache, capacity and hybrid
    PMU; `allowed` is this process's affinity unless given."""
    root = pathlib.Path(sys_root)
    cpu_root = root / "devices" / "system" / "cpu"
    online = read_cpus(cpu_root / "online")
    if online is None:
        online = sorted(int(d.name[3:]) for d in cpu_root.glob("cpu[0-9]*") if d.name[3:].isdigit())
    pmu_of: dict[int, str] = {}
    for pmu in ("cpu_core", "cpu_atom"):
        for cpu in read_cpus(root / "devices" / pmu / "cpus") or []:
            pmu_of[cpu] = pmu
    members: dict[tuple, list[int]] = {}
    facts: dict[tuple, tuple[int, int, int, int | None]] = {}
    for cpu in online:
        directory = cpu_root / f"cpu{cpu}"
        topology = directory / "topology"
        siblings = read_cpus(topology / "core_cpus_list") or read_cpus(topology / "thread_siblings_list")
        package = read_int(topology / "physical_package_id") or 0
        if siblings:
            key: tuple = ("siblings", tuple(sorted(set(siblings) & set(online))))
        else:
            core_id = read_int(topology / "core_id")
            key = ("id", package, read_int(topology / "die_id") or 0, -1 - cpu if core_id is None else core_id)
        nodes = sorted(int(d.name[4:]) for d in directory.glob("node[0-9]*") if d.name[4:].isdigit())
        members.setdefault(key, []).append(cpu)
        capacity = read_int(directory / "cpu_capacity")
        if key not in facts:
            facts[key] = (package, nodes[0] if nodes else 0, last_level_cache(directory), capacity)
        elif capacity is not None:
            held = facts[key]
            facts[key] = (held[0], held[1], held[2], max(capacity, held[3] or 0))
    cores = []
    for key, cpus in members.items():
        package, node, llc, capacity = facts[key]
        ordered = tuple(sorted(cpus))
        cores.append(Core(ordered, package, node, llc, capacity, pmu_of.get(ordered[0])))
    cores.sort(key=lambda core: core.first)
    if allowed is None:
        allowed = set(os.sched_getaffinity(0))
    return Topology(tuple(cores), frozenset(allowed), model_name(pathlib.Path(cpuinfo)))


# -- the layout ----------------------------------------------------------------------------------------------

@dataclass(frozen=True)
class Layout:
    """The CPUs of each role of a plan, core by core in the order the rule gave them, and of the harness."""

    plan: str
    roles: tuple[str, ...]
    groups: dict[str, tuple[tuple[int, ...], ...]]
    origin: dict[str, str]
    harness: tuple[int, ...]
    tier: tuple[int, ...] | None
    how: str
    topology: Topology
    floor: dict[str, Floor] = field(default_factory=dict)

    def cpus(self, role: str) -> list[int]:
        return sorted(cpu for group in self.groups[role] for cpu in group)

    def spec(self, role: str) -> str:
        return cpu_spec(self.cpus(role))

    def cores(self, role: str) -> tuple[tuple[int, ...], ...]:
        return self.groups[role]

    def spread(self, role: str) -> list[int]:
        """The role's CPUs one core at a time: the first CPU of each core, then the second of each, so the
        first N are N physical cores while the role has as many."""
        groups = self.groups[role]
        return [group[i] for i in range(max((len(g) for g in groups), default=0)) for group in groups
                if i < len(group)]

    def measured(self) -> list[int]:
        return sorted(cpu for role in self.roles for cpu in self.cpus(role))

    def class_of(self, role: str) -> str:
        kinds = sorted({core.kind() for core in (self.topology.core_of(g[0]) for g in self.groups[role])
                        if core is not None})
        return kinds[0] if len(kinds) == 1 else f"mixed ({', '.join(kinds)})"

    def whole(self, role: str) -> bool:
        """Whether every core the role touches is the role's in full."""
        for group in self.groups[role]:
            core = self.topology.core_of(group[0])
            if core is None or tuple(sorted(group)) != core.cpus:
                return False
        return True

    def record(self) -> dict:
        return {"schema": SCHEMA, "plan": self.plan,
                "roles": {role: self.cpus(role) for role in self.roles},
                "cores": {role: [list(g) for g in self.groups[role]] for role in self.roles},
                "classes": {role: self.class_of(role) for role in self.roles},
                "whole_cores": {role: self.whole(role) for role in self.roles},
                "origin": dict(self.origin), "harness": list(self.harness),
                "tier": list(self.tier) if self.tier is not None else None, "how": self.how,
                "topology": self.topology.summary(),
                **({"floor": {role: {"cpus": f.cpus, "why": f.why} for role, f in sorted(self.floor.items())}}
                   if self.floor else {})}

    def said(self) -> str:
        return describe(self.record())

    def pin_harness(self) -> None:
        """Pins the calling thread, and what it starts from now on, to the harness's CPUs, so the runner's own
        work never lands on a measured CPU. Called once its build is done and before its first measurement:
        a build pinned to one core would crawl."""
        if self.harness:
            os.sched_setaffinity(0, set(self.harness))


def harness_core(topology: Topology) -> Core:
    """The core of SYSTEM_CPU when this process may run on one of its CPUs, else the lowest core it may."""
    system = topology.core_of(SYSTEM_CPU)
    if system is not None and any(cpu in topology.allowed for cpu in system.cpus):
        return system
    for core in topology.cores:
        if any(cpu in topology.allowed for cpu in core.cpus):
            return core
    raise Refused(f"this process may run on none of this host's online CPUs ({cpu_spec(topology.online)})")


def given_cpus(topology: Topology, said: str, spec: str, kept: set[Core]) -> list[int]:
    try:
        cpus = sorted(set(cpu_list(spec)))
    except ValueError:
        cpus = []
    if not cpus:
        raise Refused(f"{said} is not a CPU list (6,7 or 4-7)")
    offline = [cpu for cpu in cpus if topology.core_of(cpu) is None]
    if offline:
        raise Refused(f"{said} names CPU {cpu_spec(offline)}, which this host does not have online (online: "
                      f"{cpu_spec(topology.online)})")
    outside = [cpu for cpu in cpus if cpu not in topology.allowed]
    if outside:
        raise Refused(f"{said} names CPU {cpu_spec(outside)}, which this process may not run on (it may run on "
                      f"{cpu_spec(set(topology.online) & topology.allowed)})")
    apart = [cpu for cpu in cpus if topology.core_of(cpu) in kept]
    if apart:
        cores = " and ".join(cpu_spec(core.cpus) for core in sorted(kept, key=lambda core: core.first))
        raise Refused(f"{said} names CPU {cpu_spec(apart)}, of a core left to the system and the harness "
                      f"({cores}: the core of CPU {SYSTEM_CPU} and the harness's)")
    return cpus


def allot(pool: list[Core], need: list[int], least: list[int] | None = None) -> list[list[Core]] | None:
    """Consecutive cores of `pool` for each role in turn: `need` cores, and more while the role has fewer CPUs
    than its `least` (MIN_ROLE_CPUS when not given); None when the pool runs out first."""
    out: list[list[Core]] = []
    at = 0
    for count, fewest in zip(need, least or [MIN_ROLE_CPUS] * len(need)):
        chunk: list[Core] = []
        while len(chunk) < count or sum(len(core.cpus) for core in chunk) < fewest:
            if at >= len(pool):
                return None
            chunk.append(pool[at])
            at += 1
        out.append(chunk)
    return out


def derive(topology: Topology, plan: str, roles, given: dict[str, str] | None = None,
           labels: dict[str, str] | None = None, avoid=frozenset(), floor: dict[str, Floor] | None = None) -> Layout:
    """The layout of `plan` for `roles` (one name a position of the plan) on `topology`: each role in
    `given` with a non-empty CPU list held to it once checked, every other derived by the rule (the module's
    doc), past every core holding a CPU of `avoid`, each role of `floor` given its floor's CPUs at the least.
    Refused with the sentence that says why."""
    roles = tuple(roles)
    given = {role: spec for role, spec in (given or {}).items() if spec}
    labels = labels or {}
    floor = dict(floor or {})
    tiers = PLANS.get(plan)
    if tiers is None:
        raise Refused(f"no plan {plan} (the plans: {', '.join(PLANS)})")
    if len(roles) != len(tiers[0]) or len(set(roles)) != len(roles):
        raise Refused(f"plan {plan} places {len(tiers[0])} distinct roles, and {len(roles)} were named "
                      f"({', '.join(roles)})")
    unknown = sorted((set(given) | set(floor)) - set(roles))
    if unknown:
        raise Refused(f"{', '.join(unknown)} is no role of this layout ({', '.join(roles)})")
    harness = harness_core(topology)
    kept = {harness} | ({topology.core_of(SYSTEM_CPU)} - {None})
    fixed: dict[str, list[int]] = {}
    for role in roles:
        if role in given:
            said = f"{role} ({labels[role]}={given[role]})" if role in labels else f"{role}={given[role]}"
            fixed[role] = given_cpus(topology, said, given[role], kept)
            if role in floor and len(fixed[role]) < floor[role].cpus:
                raise Refused(f"{said} gives {len(fixed[role])} CPU{'' if len(fixed[role]) == 1 else 's'}, and the "
                              f"{role} side needs {floor[role].cpus} at the least: {floor[role].why}")
    named = list(fixed)
    for i, first in enumerate(named):
        for second in named[i + 1:]:
            both = sorted(set(fixed[first]) & set(fixed[second]))
            if both:
                raise Refused(f"{first} and {second} both name CPU {cpu_spec(both)}")
            shared = ({topology.core_of(c) for c in fixed[first]} & {topology.core_of(c) for c in fixed[second]})
            if shared:
                core = min(shared, key=lambda c: c.first)
                raise Refused(f"{first} and {second} share the physical core {cpu_spec(core.cpus)} (SMT siblings): "
                              f"two measured roles on one core measure each other")
    groups: dict[str, tuple[tuple[int, ...], ...]] = {}
    for role, cpus in fixed.items():
        by_core: dict[int, list[int]] = {}
        for cpu in cpus:
            by_core.setdefault(topology.core_of(cpu).first, []).append(cpu)
        groups[role] = tuple(tuple(by_core[first]) for first in sorted(by_core))
    origin = {role: "given" if role in fixed else "derived" for role in roles}
    harness_cpus = tuple(cpu for cpu in harness.cpus if cpu in topology.allowed)
    apart = f"the core of CPU {SYSTEM_CPU} left to the system"
    if harness != topology.core_of(SYSTEM_CPU):
        apart += f" and the core of CPU {harness.first} to the harness"
    missing = [role for role in roles if role not in fixed]
    asked = "".join(f", {role} {floor[role].cpus} CPUs at the least for {floor[role].why}"
                    for role in roles if role in floor)
    if not missing:
        return Layout(plan, roles, groups, origin, harness_cpus, None, f"given{asked}; {apart}", topology, floor)
    touched = {topology.core_of(cpu) for cpus in fixed.values() for cpu in cpus}
    candidates = [core for core in topology.cores
                  if core not in kept and core not in touched and all(c in topology.allowed for c in core.cpus)
                  and not set(core.cpus) & set(avoid)]
    ordered = sorted(candidates, key=lambda core: (core.rank(), core.llc, core.package, core.first))
    nodes = sorted({core.node for core in ordered})
    pools = [(f"node {node}", [core for core in ordered if core.node == node]) for node in nodes]
    if len(nodes) > 1:
        pools.append(("every node", ordered))
    least = [max(MIN_ROLE_CPUS, floor[role].cpus if role in floor else 0) for role in missing]
    for index, tier in enumerate(tiers):
        need = [tier[roles.index(role)] for role in missing]
        for where, pool in pools:
            taken = allot(pool, need, least)
            if taken is None:
                continue
            for role, chunk in zip(missing, taken):
                groups[role] = tuple(core.cpus for core in chunk)
            each = ", ".join(f"{role} {len(chunk)} core{'' if len(chunk) == 1 else 's'}"
                             for role, chunk in zip(missing, taken))
            how = (f"{' and '.join(missing)} derived by plan {plan}, tier {index + 1} of {len(tiers)} ({each}), "
                   f"on {where}{asked}; {apart}")
            return Layout(plan, roles, {role: groups[role] for role in roles}, origin, harness_cpus,
                          tuple(len(groups[role]) for role in roles), how, topology, floor)
    fewest = sum(tiers[-1][roles.index(role)] for role in missing)
    beside = ", the given roles' cores" if touched else ""
    busy = " and the busy cores" if avoid else ""
    cpus = sum(len(core.cpus) for core in candidates)
    raise Refused(f"this host has {len(candidates)} whole core{'' if len(candidates) == 1 else 's'} this process "
                  f"may run on outside the core of CPU {SYSTEM_CPU}{beside}{busy} ({cpus} "
                  f"CPU{'' if cpus == 1 else 's'}), and plan {plan} needs {fewest} for {' and '.join(missing)} at "
                  f"the least, and {MIN_ROLE_CPUS} CPUs a role{asked}; name the CPUs of each role to run here")


def shared(topology: Topology, roles, why: str) -> Layout:
    """Every role of `roles` on every CPU this process may run on, for a run whose figures no one judges and whose
    host's plan has no cores apart for them (`why`, the refusal of `derive`): what the roles lose beside each other is
    time. The harness is where `derive` puts it."""
    roles = tuple(roles)
    cores = tuple(own for core in topology.cores
                  if (own := tuple(cpu for cpu in core.cpus if cpu in topology.allowed)))
    harness = tuple(cpu for cpu in harness_core(topology).cpus if cpu in topology.allowed)
    return Layout("shared", roles, {role: cores for role in roles}, {role: "shared" for role in roles}, harness, None,
                  f"{' and '.join(roles)} on every CPU this process may run on, since {why}", topology, {})


def resolve(plan: str, given: dict[str, str], labels: dict[str, str] | None = None,
            topology: Topology | None = None, floor: dict[str, Floor] | None = None) -> Layout:
    """The layout of a runner: `given` maps each role, in the plan's order, to its flag's CPU list (empty to
    derive it); this host's topology unless one is given; `floor` what the measurement asks of a role."""
    return derive(topology or read_topology(), plan, list(given), given, labels, floor=floor)


# -- the record ----------------------------------------------------------------------------------------------

def check_record(doc: object, where: str = "the layout") -> dict:
    """A layout record as a reading carries it, or Refused."""
    if not isinstance(doc, dict) or doc.get("schema") != SCHEMA:
        raise Refused(f"{where} is not a layout of schema {SCHEMA}")
    roles = doc.get("roles")
    if not isinstance(roles, dict) or not roles or not all(
            isinstance(cpus, list) and cpus and all(isinstance(c, int) and not isinstance(c, bool) for c in cpus)
            for cpus in roles.values()):
        raise Refused(f"{where} names no CPUs of its roles")
    return doc


def recorded(record: object, flags: dict[str, str], fixed: dict[str, str]) -> dict:
    """The layout a reading's record states (`record["layout"]`); for a reading made before the record, its
    roles from the record's flags (`flags`: role to record key) when it has them all, else from its runner's
    old fixed default (`fixed`: role to CPU list), marked LEGACY either way."""
    layout = record.get("layout") if isinstance(record, dict) else None
    if layout is not None:
        return check_record(layout, "the reading's layout")
    if flags and isinstance(record, dict) and all(isinstance(record.get(key), str) and record.get(key)
                                                  for key in flags.values()):
        roles, legacy = {role: sorted(set(cpu_list(record[key]))) for role, key in flags.items()}, "flags"
    else:
        roles, legacy = {role: sorted(set(cpu_list(spec))) for role, spec in fixed.items()}, "fixed-default"
    return {"schema": SCHEMA, "legacy": legacy, "roles": roles, "how": LEGACY_SAID[legacy]}


def describe(layout: dict) -> str:
    """One line: each role's CPUs and the harness's, and how they were chosen."""
    roles = ", ".join(f"{role} {cpu_spec(cpus)}" for role, cpus in layout.get("roles", {}).items())
    harness = layout.get("harness")
    shown = f"{roles}; harness {cpu_spec(harness)}" if harness else roles
    return f"{shown} ({layout.get('how', 'no account of how')})"


def comparable(first: dict, second: dict) -> str | None:
    """None when two layout records place their measured roles alike (the same role names on the same CPUs,
    grouped in the same cores, of the same classes, where both records say), else the sentence that says
    which role differs. A LEGACY record states its CPUs alone, so against one only the CPUs are compared."""
    a, b = first.get("roles") or {}, second.get("roles") or {}
    if set(a) != set(b):
        return f"the readings place other roles ({', '.join(sorted(a))} and {', '.join(sorted(b))})"
    for role in sorted(a):
        if sorted(a[role]) != sorted(b[role]):
            return f"the {role} role ran on CPUs {cpu_spec(a[role])} in one and {cpu_spec(b[role])} in the other"
        cores = [sorted(sorted(g) for g in (doc.get("cores") or {}).get(role, [])) for doc in (first, second)]
        if all(cores) and cores[0] != cores[1]:
            return (f"the {role} role's CPUs are grouped in other physical cores "
                    f"({' '.join(map(cpu_spec, cores[0]))} and {' '.join(map(cpu_spec, cores[1]))})")
        classes = [(doc.get("classes") or {}).get(role) for doc in (first, second)]
        if all(classes) and classes[0] != classes[1]:
            return f"the {role} role ran on {classes[0]} cores in one and {classes[1]} cores in the other"
    return None


def shell_lines(layout: Layout) -> list[str]:
    """What the command prints for a shell to read: the CPU lists, how, and the record."""
    return [" ".join([*(layout.spec(role) for role in layout.roles), cpu_spec(layout.harness) or "-"]),
            layout.how, json.dumps(layout.record(), sort_keys=True)]


# -- the commands --------------------------------------------------------------------------------------------

def busy_shares(seconds: float) -> dict[int, float]:
    """Each CPU's busy share over `seconds` (/proc/stat: user, nice, system and steal over every column)."""

    def sample() -> dict[int, tuple[int, int]]:
        out = {}
        with open("/proc/stat", encoding="ascii") as stat:
            for line in stat:
                words = line.split()
                if words and words[0].startswith("cpu") and words[0] != "cpu":
                    ticks = [int(x) for x in words[1:9]]
                    out[int(words[0][3:])] = (ticks[0] + ticks[1] + ticks[2] + ticks[7], sum(ticks))
        return out

    first = sample()
    time.sleep(seconds)
    second = sample()
    return {cpu: (second[cpu][0] - first[cpu][0]) / max(1, second[cpu][1] - first[cpu][1])
            for cpu in second if cpu in first}


def core_lines(topology: Topology, busy: dict[int, float] | None = None) -> list[str]:
    out = []
    for core in topology.cores:
        shares = "" if busy is None else "  busy " + " ".join(
            f"cpu{cpu} {busy.get(cpu, 0.0) * 100:.1f}%" for cpu in core.cpus)
        out.append(f"  core {cpu_spec(core.cpus):<8} {core.kind():<12} node {core.node} llc {core.llc}{shares}")
    return out


def cmd_show() -> int:
    topology = read_topology()
    print(f"cpu-layout: {json.dumps(topology.summary(), sort_keys=True)}")
    for line in core_lines(topology):
        print(line)
    status = 0
    for plan, roles in DEFAULT_ROLES.items():
        try:
            print(f"cpu-layout: plan {plan}: {derive(topology, plan, roles).said()}")
        except Refused as why:
            print(f"cpu-layout: plan {plan}: refused: {why}")
            status = 2
    return status


def cmd_idle(seconds: float, plan: str) -> int:
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
    from nodrop import FOREIGN_LIMIT  # noqa: E402 -- the share a measured CPU may lose to something else

    topology = read_topology()
    busy = busy_shares(seconds)
    for line in core_lines(topology, busy):
        print(line)
    roles = DEFAULT_ROLES.get(plan)
    if roles is None:
        print(f"cpu-layout: no plan {plan} (the plans: {', '.join(PLANS)})", file=sys.stderr)
        return 64
    try:
        layout = derive(topology, plan, roles)
    except Refused as why:
        print(f"cpu-layout: refused: {why}", file=sys.stderr)
        return 2
    print(f"cpu-layout: derived: {layout.said()}")
    hot = {cpu for cpu, share in busy.items() if share > FOREIGN_LIMIT}
    if not hot & set(layout.measured()):
        print(f"cpu-layout: every CPU of the derived layout was at most {FOREIGN_LIMIT * 100:.0f}% busy")
        return 0
    try:
        quiet = derive(topology, plan, roles, avoid=hot)
    except Refused as why:
        print(f"cpu-layout: the derived layout has busy CPUs ({cpu_spec(hot & set(layout.measured()))}) and none "
              f"is left without them: {why}")
        return 1
    print(f"cpu-layout: the derived layout has busy CPUs ({cpu_spec(hot & set(layout.measured()))}); the rule "
          f"past them, to give by hand (its readings compare only with readings of the same layout):")
    print(" ".join(f"{role}={quiet.spec(role)}" for role in roles))
    return 0


def cmd_layout(plan: str, words: list[str]) -> int:
    given: dict[str, str] = {}
    labels: dict[str, str] = {}
    floor: dict[str, Floor] = {}
    if len(words) >= 2 and words[-2] == "--fanout":
        role, eq, count = words[-1].partition("=")
        try:
            floor[role] = fanout_floor(int(count))
        except ValueError:
            eq = ""
        if not eq or not role:
            print(__doc__, file=sys.stderr)
            return 64
        words = words[:-2]
    for word in words:
        name, eq, spec = word.partition("=")
        role, _, label = name.partition(":")
        if not eq or not role or role in given:
            print(__doc__, file=sys.stderr)
            return 64
        given[role] = spec
        if label:
            labels[role] = label
    try:
        layout = derive(read_topology(), plan, list(given), given, labels, floor=floor)
    except Refused as why:
        print(f"cpu-layout: {why}", file=sys.stderr)
        return 2
    for line in shell_lines(layout):
        print(line)
    return 0


# -- the selftest --------------------------------------------------------------------------------------------

def fake_sys(root: pathlib.Path, cores: list[list[int]], node_of=None, llc_of=None, pmus=None,
             capacity_of=None, online: list[int] | None = None) -> pathlib.Path:
    """A /sys tree of `cores` (each a list of CPUs) under `root`: `node_of` and `llc_of` map a core's index
    to its NUMA node and to the index of the core whose CPUs open its cache group, `pmus` a hybrid PMU's name
    to its CPUs, `capacity_of` a core's index to its capacity."""
    cpu_root = root / "devices" / "system" / "cpu"
    cpu_root.mkdir(parents=True)
    every = sorted(cpu for core in cores for cpu in core)
    (cpu_root / "online").write_text(cpu_spec(online if online is not None else every) + "\n")
    for index, core in enumerate(cores):
        group = llc_of(index) if llc_of else None
        shared = every if group is None else sorted(c for i, k in enumerate(cores) if llc_of(i) == group for c in k)
        for cpu in core:
            directory = cpu_root / f"cpu{cpu}"
            (directory / "topology").mkdir(parents=True)
            (directory / "topology" / "physical_package_id").write_text("0\n")
            (directory / "topology" / "core_id").write_text(f"{index}\n")
            (directory / "topology" / "thread_siblings_list").write_text(cpu_spec(core) + "\n")
            (directory / f"node{node_of(index) if node_of else 0}").mkdir()
            for number, (level, kind, cpus) in enumerate(((1, "Instruction", core), (1, "Data", core),
                                                          (3, "Unified", shared))):
                index_dir = directory / "cache" / f"index{number}"
                index_dir.mkdir(parents=True)
                (index_dir / "level").write_text(f"{level}\n")
                (index_dir / "type").write_text(f"{kind}\n")
                (index_dir / "shared_cpu_list").write_text(cpu_spec(cpus) + "\n")
            if capacity_of is not None:
                (directory / "cpu_capacity").write_text(f"{capacity_of(index)}\n")
    for pmu, cpus in (pmus or {}).items():
        (root / "devices" / pmu).mkdir(parents=True)
        (root / "devices" / pmu / "cpus").write_text(cpu_spec(cpus) + "\n")
    return root


def cmd_selftest() -> int:
    ok = 0
    bad = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
        else:
            bad += 1
            print(f"  cpu-layout selftest FAIL: {name}", file=sys.stderr)

    def refused(call) -> str:
        try:
            call()
        except Refused as why:
            return str(why)
        return ""

    expect("a CPU list reads ranges and single CPUs in the order named",
           cpu_list("6-9,12") == [6, 7, 8, 9, 12] and cpu_list("6,7") == [6, 7] and cpu_list("") == [])
    expect("a CPU list that is no list is a ValueError",
           all(isinstance(refused_value(lambda s=s: cpu_list(s)), ValueError) for s in ("x", "3-1", "-1", "1-2-3")))
    expect("a CPU spec is the shortest list that reads back",
           cpu_spec([0, 1, 2, 3, 8]) == "0-3,8" and cpu_spec([1, 5]) == "1,5" and cpu_spec([7, 6, 5]) == "5-7"
           and cpu_list(cpu_spec([2, 3, 4, 9, 10, 12])) == [2, 3, 4, 9, 10, 12])

    with tempfile.TemporaryDirectory(prefix="cpu-layout-selftest-") as tmp:
        base = pathlib.Path(tmp)
        # Eight CPUs, four cores of two threads, core i holding CPUs i and i + 4.
        eight = read_topology(fake_sys(base / "eight", [[i, i + 4] for i in range(4)]), set(range(8)),
                              base / "none")
        # Thirty-two CPUs, sixteen cores of two threads (core i holds i and i + 16), two NUMA nodes of eight
        # cores, each its own last-level cache.
        thirty_two = read_topology(fake_sys(base / "thirty-two", [[i, i + 16] for i in range(16)],
                                            node_of=lambda i: i // 8, llc_of=lambda i: (i // 8) * 8),
                                   set(range(32)), base / "none")
        # Twenty-two CPUs, a hybrid: six performance cores of two threads (core i holds 2i and 2i + 1), then ten
        # efficiency cores of one.
        hybrid_cores = [[2 * i, 2 * i + 1] for i in range(6)] + [[c] for c in range(12, 22)]
        hybrid = read_topology(fake_sys(base / "hybrid", hybrid_cores,
                                        pmus={"cpu_core": list(range(12)), "cpu_atom": list(range(12, 22))}),
                               set(range(22)), base / "none")
        # Four CPUs, two cores of two threads: one core past the core of CPU 0.
        small = read_topology(fake_sys(base / "small", [[0, 2], [1, 3]]), set(range(4)), base / "none")
        # The same hybrid with no PMU files: the cores of more threads still come first.
        bare = read_topology(fake_sys(base / "bare", hybrid_cores), set(range(22)), base / "none")
        # Big and little cores by capacity, the little ones first in number.
        sized = read_topology(fake_sys(base / "sized", [[i] for i in range(8)],
                                       capacity_of=lambda i: 512 if i < 4 else 1024), set(range(8)), base / "none")
        # Eight and four CPUs of one thread a core: a host without SMT.
        flat8 = read_topology(fake_sys(base / "flat8", [[i] for i in range(8)]), set(range(8)), base / "none")
        flat4 = read_topology(fake_sys(base / "flat4", [[i] for i in range(4)]), set(range(4)), base / "none")
        offline = read_topology(fake_sys(base / "offline", [[i, i + 4] for i in range(4)], online=[0, 1, 2, 3, 4, 5]),
                                None, base / "none")

    expect("the topology groups SMT siblings into one core and reads the summary",
           [core.cpus for core in eight.cores] == [(0, 4), (1, 5), (2, 6), (3, 7)]
           and eight.summary()["cores"] == 4 and eight.summary()["threads_per_core"] == {"2": 4}
           and eight.summary()["online"] == "0-7" and eight.summary()["model"] == "unknown")
    expect("the topology reads NUMA nodes and last-level caches",
           thirty_two.summary()["nodes"] == 2 and thirty_two.summary()["llc_groups"] == 2
           and thirty_two.core_of(24).node == 1 and thirty_two.core_of(24).llc == 8)
    expect("the topology reads a hybrid's PMUs and a core's capacity",
           hybrid.core_of(3).kind() == "cpu_core" and hybrid.core_of(15).kind() == "cpu_atom"
           and sized.core_of(5).kind() == "capacity-1024" and bare.core_of(15).kind() == "uniform")
    expect("an offline CPU is no CPU of its core",
           [core.cpus for core in offline.cores] == [(0, 4), (1, 5), (2,), (3,)])

    pair = derive(eight, "pair", ("client", "server"))
    expect("an eight-thread host falls back to one whole core a side, past the core of CPU 0",
           pair.cpus("client") == [1, 5] and pair.cpus("server") == [2, 6] and pair.harness == (0, 4)
           and pair.tier == (1, 1) and "tier 2 of 2" in pair.how)
    routed = derive(eight, "routed", ("client", "server", "router"))
    expect("the routed plan on eight threads gives the router the last core",
           [routed.cpus(r) for r in ("client", "server", "router")] == [[1, 5], [2, 6], [3, 7]]
           and routed.tier == (1, 1, 1))
    expect("the same topology, affinity and plan give the same layout",
           derive(eight, "pair", ("client", "server")).record() == pair.record())

    wide = derive(thirty_two, "pair", ("client", "server"))
    expect("a pair on thirty-two threads takes two whole cores a side on the first node",
           wide.cpus("client") == [1, 2, 17, 18] and wide.cpus("server") == [3, 4, 19, 20]
           and wide.tier == (2, 2) and "on node 0" in wide.how
           and wide.cores("client") == ((1, 17), (2, 18)))
    spanned = derive(thirty_two, "routed", ("client", "server", "router"))
    expect("a routed layout too large for one node spans the host and says so",
           spanned.tier == (2, 2, 8) and "every node" in spanned.how
           and [g[0] for g in spanned.cores("router")] == list(range(5, 13)))
    expect("a role's spread order is one CPU a core before the second threads",
           spanned.spread("router")[:8] == list(range(5, 13)) and spanned.spread("client") == [1, 2, 17, 18])

    flat_pair = derive(flat8, "pair", ("client", "server"))
    expect("a pair on eight CPUs without SMT takes two cores a side past CPU 0",
           flat_pair.cpus("client") == [1, 2] and flat_pair.cpus("server") == [3, 4] and flat_pair.harness == (0,))
    flat_routed = derive(flat8, "routed", ("client", "server", "router"))
    expect("a role of one single-thread core is given a second, so no role runs on one CPU",
           [flat_routed.cpus(r) for r in ("client", "server", "router")] == [[1, 2], [3, 4], [5, 6, 7]]
           and flat_routed.tier == (2, 2, 3) and "tier 3 of 5" in flat_routed.how)
    expect("a host without SMT too small for two CPUs a role is refused, and says so",
           "and 2 CPUs a role" in refused(lambda: derive(flat4, "pair", ("client", "server"))))
    expect("given roles may name one CPU each: the floor is the rule's, not a check of a given layout",
           derive(flat8, "pair", ("client", "server"), {"client": "1", "server": "2"}).cpus("server") == [2])
    mixed = derive(hybrid, "pair", ("client", "server"))
    expect("on a hybrid host each side is two performance cores past the core of CPU 0",
           mixed.cpus("client") == [2, 3, 4, 5] and mixed.cpus("server") == [6, 7, 8, 9]
           and mixed.class_of("client") == "cpu_core")
    expect("without PMU files the cores of more threads still come first",
           derive(bare, "pair", ("client", "server")).cpus("client") == [2, 3, 4, 5])
    hybrid_routed = derive(hybrid, "routed", ("client", "server", "router"))
    expect("a router side past the performance cores is recorded as mixed",
           hybrid_routed.cpus("router") == [10, 11, *range(12, 19)]
           and hybrid_routed.class_of("router") == "mixed (cpu_atom, cpu_core)"
           and hybrid_routed.record()["classes"]["router"].startswith("mixed"))
    expect("the big cores by capacity come first",
           derive(sized, "pair", ("client", "server")).cpus("client") == [4, 5])
    expect("a host with one core past the core of CPU 0 is refused, and says so",
           refused(lambda: derive(small, "pair", ("client", "server"))).startswith("this host has 1 whole core")
           and "needs 2" in refused(lambda: derive(small, "pair", ("client", "server"))))
    expect("a core one of whose CPUs this process may not run on is not a candidate",
           derive(Topology(eight.cores, frozenset({0, 1, 2, 3, 4, 5, 6}), "m"), "pair", ("c", "s")).cpus("s")
           == [2, 6]
           and refused(lambda: derive(Topology(eight.cores, frozenset({0, 1, 2, 3, 4, 5, 6}), "m"), "routed",
                                      ("c", "s", "r"))).startswith("this host has 2 whole cores"))
    both = shared(small, ("client", "server"), "it fits none")
    expect("a run no one judges puts both sides on every CPU of a host the plan does not fit, and its record says so",
           both.cpus("client") == both.cpus("server") == [0, 1, 2, 3] and both.harness == (0, 2)
           and check_record(both.record())["origin"] == {"client": "shared", "server": "shared"}
           and both.how == "client and server on every CPU this process may run on, since it fits none"
           and shared(Topology(eight.cores, frozenset({1, 5, 6}), "m"), ("c", "s"), "").groups["s"] == ((1, 5), (6,)))
    unpinned = derive(Topology(eight.cores, frozenset({1, 2, 3, 5, 6, 7}), "m"), "pair", ("c", "s"))
    expect("a process that may not run on the core of CPU 0 gives the harness the lowest core it may",
           unpinned.harness == (1, 5) and unpinned.cpus("c") == [2, 6] and unpinned.cpus("s") == [3, 7]
           and "the core of CPU 1 to the harness" in unpinned.how)
    expect("a layout past busy cores leaves them out",
           derive(eight, "pair", ("c", "s"), avoid={1}).cpus("c") == [2, 6])

    held = derive(eight, "pair", ("client", "server"), {"client": "1,5", "server": "2,6"})
    expect("two given roles are held as given, and say so",
           held.cpus("client") == [1, 5] and held.origin == {"client": "given", "server": "given"}
           and held.tier is None and held.whole("client"))
    one = derive(eight, "pair", ("client", "server"), {"client": "3,7"})
    expect("a given role is kept and the other is derived past its core",
           one.cpus("server") == [1, 2, 5, 6] and one.origin == {"client": "given", "server": "derived"})
    part = derive(eight, "pair", ("pub", "sub"), {"pub": "1", "sub": "2"})
    expect("a given role may take part of a core, and its record says so",
           part.record()["whole_cores"] == {"pub": False, "sub": False})
    labels = {"client": "PICO_CMP_CLIENT_CPUS"}
    expect("a given CPU list that is no list is refused by its label",
           refused(lambda: derive(eight, "pair", ("client", "server"), {"client": "x"}, labels))
           .startswith("client (PICO_CMP_CLIENT_CPUS=x) is not a CPU list"))
    expect("a given CPU the host does not have online is refused",
           "which this host does not have online" in refused(
               lambda: derive(eight, "pair", ("client", "server"), {"client": "6,7,8"})))
    expect("a given CPU this process may not run on is refused",
           "which this process may not run on" in refused(
               lambda: derive(Topology(eight.cores, frozenset(range(7)), "m"), "pair", ("c", "s"), {"c": "3,7"})))
    expect("a given CPU of the core of CPU 0 is refused",
           "left to the system and the harness" in refused(
               lambda: derive(eight, "pair", ("client", "server"), {"client": "4"})))
    expect("two given roles that name one CPU are refused",
           refused(lambda: derive(eight, "pair", ("client", "server"), {"client": "1,5", "server": "5,2"}))
           == "client and server both name CPU 5")
    expect("two given roles on SMT siblings of one core are refused",
           refused(lambda: derive(eight, "pair", ("client", "server"), {"client": "1", "server": "5"}))
           .startswith("client and server share the physical core 1,5"))
    expect("an unknown plan, a wrong count of roles and a role given that is not one are refused",
           refused(lambda: derive(eight, "triple", ("a",))).startswith("no plan triple")
           and refused(lambda: derive(eight, "pair", ("a",))).startswith("plan pair places 2")
           and refused(lambda: derive(eight, "pair", ("a", "b"), {"c": "1"})).startswith("c is no role"))

    # A fan-out's shape: the subscribers' side in proportion to its subscribers.
    roles3 = ("client", "server", "router")
    expect("a fan-out's subscribers' side is given more than its least demand over the saturated share",
           fanout_cpus(1) == 1 and fanout_cpus(16) == 3 and fanout_cpus(128) == 18
           and fanout_cpus(36) == 6 and isinstance(refused_value(lambda: fanout_cpus(0)), ValueError))
    sixteen = fanout_floor(16)
    expect("the fan-out floor states its subscribers and the measured share",
           sixteen.cpus == 3 and "a fan-out to 16 subscribers" in sixteen.why and "1/8 of a CPU" in sixteen.why
           and "under 90% of the side" in sixteen.why and "1 subscriber," in fanout_floor(1).why)
    small_fan = refused(lambda: derive(eight, "routed", roles3, floor={"server": sixteen}))
    expect("an eight-thread host cannot hold sixteen subscribers' side beside the client and router, and says so",
           small_fan.startswith("this host has 3 whole cores") and "(6 CPUs)" in small_fan
           and "server 3 CPUs at the least for a fan-out to 16 subscribers" in small_fan)
    one_fan = derive(eight, "routed", roles3, floor={"server": fanout_floor(1)})
    expect("one subscriber asks no more than the plan gives, and the record states the floor",
           one_fan.groups == routed.groups and one_fan.record()["floor"]["server"]["cpus"] == 1
           and "floor" not in routed.record())
    wide_fan = derive(thirty_two, "routed", roles3, floor={"server": sixteen})
    expect("thirty-two threads give sixteen subscribers' side whole cores of three CPUs or more",
           wide_fan.cpus("server") == [3, 4, 19, 20] and wide_fan.whole("server")
           and wide_fan.tier == (2, 2, 8) and wide_fan.record()["floor"]["server"]["cpus"] == 3
           and "server 3 CPUs at the least for a fan-out to 16 subscribers" in wide_fan.how)
    wide_128 = derive(thirty_two, "routed", roles3, floor={"server": fanout_floor(128)})
    expect("a floor larger than its tier's cores takes cores until it holds, in the first tier that fits",
           len(wide_128.cpus("server")) == 18 and wide_128.tier == (2, 9, 4) and "tier 2 of 5" in wide_128.how
           and wide_128.cpus("router") == [12, 13, 14, 15, 28, 29, 30, 31])
    flat_fan = derive(flat8, "routed", roles3, floor={"server": sixteen})
    expect("a host without SMT gives the side one core a CPU",
           [flat_fan.cpus(r) for r in roles3] == [[1, 2], [3, 4, 5], [6, 7]] and flat_fan.tier == (2, 3, 2))
    expect("a role given fewer CPUs than its floor is refused, and says so",
           refused(lambda: derive(thirty_two, "routed", roles3, {"server": "3,19"}, {"server": "--server-cpus"},
                                  floor={"server": sixteen}))
           .startswith("server (--server-cpus=3,19) gives 2 CPUs, and the server side needs 3 at the least")
           and derive(thirty_two, "routed", roles3, {"server": "3,4,19"}, floor={"server": sixteen})
           .cpus("server") == [3, 4, 19])
    expect("a floor of a role the layout does not place is refused",
           refused(lambda: derive(eight, "pair", ("client", "server"), floor={"router": sixteen}))
           .startswith("router is no role"))

    record = pair.record()
    expect("a record states the roles, their cores and classes, the harness and the topology",
           record["schema"] == SCHEMA and record["roles"] == {"client": [1, 5], "server": [2, 6]}
           and record["cores"] == {"client": [[1, 5]], "server": [[2, 6]]} and record["harness"] == [0, 4]
           and record["origin"] == {"client": "derived", "server": "derived"} and record["topology"]["cores"] == 4
           and check_record(json.loads(json.dumps(record))) == record)
    expect("a record of another schema, or with no CPUs, is refused",
           refused(lambda: check_record({"schema": "x"})) != ""
           and refused(lambda: check_record(dict(record, roles={"client": []}))) != "")
    expect("two records of one placement are comparable", comparable(record, json.loads(json.dumps(record))) is None)
    moved = derive(eight, "pair", ("client", "server"), avoid={1}).record()
    expect("two records on other CPUs are not comparable, and the sentence names the role",
           comparable(record, moved) == "the client role ran on CPUs 1,5 in one and 2,6 in the other")
    regrouped = dict(record, cores={"client": [[1], [5]], "server": [[2, 6]]})
    expect("the same CPUs grouped in other cores are not comparable",
           (comparable(record, regrouped) or "").startswith("the client role's CPUs are grouped"))
    reclassed = dict(record, classes={"client": "cpu_atom", "server": "uniform"})
    expect("the same cores of another class are not comparable",
           (comparable(record, reclassed) or "").startswith("the client role ran on uniform cores"))
    expect("records of other roles are not comparable",
           (comparable(record, derive(eight, "pair", ("pub", "sub")).record()) or "").startswith("the readings place"))
    flags = {"client": "client_cpus", "server": "server_cpus"}
    fixed = {"client": "4-7", "server": "8-11"}
    old = recorded({"host": "h"}, flags, fixed)
    expect("a reading with no layout and no flags is read as the old fixed default, marked LEGACY",
           old["legacy"] == "fixed-default" and old["roles"] == {"client": [4, 5, 6, 7], "server": [8, 9, 10, 11]}
           and describe(old).endswith(f"({LEGACY_SAID['fixed-default']})"))
    flagged = recorded({"client_cpus": "1,5", "server_cpus": "2,6"}, flags, fixed)
    expect("a reading with its flags and no layout is read as its flags, marked LEGACY",
           flagged["legacy"] == "flags" and flagged["roles"] == {"client": [1, 5], "server": [2, 6]})
    expect("a reading's own layout is read as it is", recorded({"layout": record}, flags, fixed) == record)
    expect("a runner that recorded no flags reads a reading with no layout as its old fixed default",
           recorded({"client_cpus": "1,5"}, {}, fixed)["legacy"] == "fixed-default")
    expect("a legacy reading compares by its CPUs alone",
           comparable(flagged, record) is None and comparable(old, record) is not None
           and comparable(old, recorded({}, flags, fixed)) is None)
    lines = shell_lines(pair)
    expect("the shell reads the CPU lists and the harness, how, and the record",
           lines[0] == "1,5 2,6 0,4" and lines[1] == pair.how and json.loads(lines[2]) == record)
    print(f"  cpu-layout selftest: {ok}/{ok + bad} arm(s) pass")
    return 0 if bad == 0 else 1


def refused_value(call) -> Exception | None:
    try:
        call()
    except Exception as why:  # noqa: BLE001 -- the selftest asks which exception it was
        return why
    return None


def main(argv: list[str]) -> int:
    if argv[1:] == ["--selftest"]:
        return cmd_selftest()
    if argv[1:] == ["show"]:
        return cmd_show()
    if len(argv) >= 2 and argv[1] == "idle" and len(argv) <= 4:
        try:
            seconds = float(argv[2]) if len(argv) > 2 else 5.0
        except ValueError:
            print(__doc__, file=sys.stderr)
            return 64
        return cmd_idle(seconds, argv[3] if len(argv) > 3 else "pair")
    if len(argv) >= 3 and argv[1] in PLANS:
        return cmd_layout(argv[1], argv[2:])
    print(__doc__, file=sys.stderr)
    return 64


if __name__ == "__main__":
    sys.exit(main(sys.argv))
