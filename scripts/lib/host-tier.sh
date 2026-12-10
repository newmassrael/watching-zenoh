#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- host-tier.sh: the tier of host a lane's time was measured on, the column a
# `test-sets timed` line carries (scripts/lib/test_sets.py). A key's seconds on
# one tier say little of another's, so the record keeps each tier apart and
# converts between two only by the keys both hold.
#
# A GitHub-hosted runner is `hosted-<image>` (`$ImageOS`, ubuntu22 for the
# ubuntu-22.04 label), the tier a hosted job asks the record for. Any other
# machine is `host-<its short name>`: bx exports no class of host to the
# command it runs, so a machine is the finest tier there is. The name is cut to
# what test_sets.py takes for a tier ([a-z0-9][a-z0-9.-]*).
#
# Sourced: defines `wz_host_tier`, which prints the tier, and runs nothing.

wz_host_tier() {
    local tier="${HOSTNAME,,}"
    tier="host-${tier%%.*}"
    [[ "${GITHUB_ACTIONS:-}" != true ]] || tier="hosted-${ImageOS:-unknown}"
    printf '%s\n' "${tier//[^a-z0-9.-]/-}"
}
