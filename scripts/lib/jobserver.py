# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""R<landing> (no register item) -- what a python program says of a jobserver to a child it starts.

`make` and cargo hand their children a pool of places to build in, by two descriptors and the variables
that name them. `subprocess` closes every descriptor above 2 in its child, so a child that is handed the
variables alone reads `--jobserver-auth=3,4` and finds nothing there: cargo warns and
takes a pool of its own, and a compiler cache fails. A program that hands on the descriptors says
so (`nondefault_legs.py`); one that does not takes the variables away."""

from __future__ import annotations

from typing import Mapping

JOBSERVER_ENV = ("MAKEFLAGS", "MFLAGS", "CARGO_MAKEFLAGS")


def without_jobserver(env: Mapping[str, str]) -> dict[str, str]:
    """`env` as a child that inherits no descriptors may be told it: no jobserver variables."""
    return {k: v for k, v in env.items() if k not in JOBSERVER_ENV}
