# shellcheck shell=bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R5007 (no register item) -- zenoh-c-fixture.sh: the zenoh-c oracle made present for a reader
# that uses one of its default locations. The defaults are the tree paths the `zenoh-c` test
# fixture is linked at (scripts/lib/fixtures.toml; install-zenoh-c.sh says why it is a fixture):
#
#   WZ_ZENOH_C_PREFIX    headers and libzenohc.so, default $WZ_ARTIFACTS/target/zenoh-c
#   WZ_ZENOH_C_REF       the source tree, default $WZ_ARTIFACTS/target/zenoh-c-ref
#   WZ_ZENOH_C_EXAMPLES  the example corpus, default <the source tree>/examples
#
# Sourced. The caller has run wz_artifact_root_init (scripts/lib/artifact-root.sh).

# wz_zenoh_c_provide: the fixture, present in this tree, unless the caller names the prefix and
# the examples (directly or through the source tree) itself: then they are the caller's and are read
# as they are, by the same rule as `zenoh_c_locations` in wz-integration-tests. Fails with the
# store's reason when the fixture cannot be made; nothing is a decline, because the tree can make it.
wz_zenoh_c_provide() {
    if [[ -n "${WZ_ZENOH_C_PREFIX:-}" \
          && ( -n "${WZ_ZENOH_C_EXAMPLES:-}" || -n "${WZ_ZENOH_C_REF:-}" ) ]]; then
        return 0
    fi
    python3 "$(dirname "${BASH_SOURCE[0]}")/fixtures.py" ensure zenoh-c >/dev/null
}
