#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# R<landing> (no register item) -- zext-include.sh: where a tree keeps the headers of wz's own C
# doors.
#
#   source scripts/lib/zext-include.sh
#   include="$(zext_include_of <tree>)" || exit 2
#
# zext_include_of prints the one directory of <tree>'s crates that holds `zext.h`, found by the file
# and not by the crate's name: a comparison builds probes against the tree of another commit too,
# which may keep the headers in another crate. A tree with none, or with two, is refused with the
# reason on stderr, since a program compiled against the wrong headers lays out other structs.
zext_include_of() {
    local header found=""
    for header in "$1"/crates/*/include/zext.h; do
        [ -f "$header" ] || continue
        if [ -n "$found" ]; then
            echo "zext-include: $1 holds zext.h twice, in $found and ${header%/zext.h}" >&2
            return 1
        fi
        found="${header%/zext.h}"
    done
    if [ -z "$found" ]; then
        echo "zext-include: no crate of $1 holds an include/zext.h" >&2
        return 1
    fi
    printf '%s\n' "$found"
}
