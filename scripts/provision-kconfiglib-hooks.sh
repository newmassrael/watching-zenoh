#!/usr/bin/env bash
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#
# The install of bx.toml's `[tools.kconfiglib-hooks]`: the pinned kconfiglib of
# scripts/provision-kconfiglib.sh for the repository's git hooks and merge drivers, in KCONFIG_PREFIX.
#
# bx puts the directory of a hook's tool first on the hook's PATH. The venv's own bin holds a
# python3, which every script the hook calls would then run by, without the modules the machine's
# python3 has. So the tool's program is the one file of a directory of its own, under a name no
# hook calls; the venv's site-packages is where scripts/lib/wz_config.py imports kconfiglib from.
set -euo pipefail

: "${KCONFIG_PREFIX:?provision-kconfiglib-hooks: KCONFIG_PREFIX names no directory to install in}"
bash "$(dirname "${BASH_SOURCE[0]}")/provision-kconfiglib.sh"
mkdir -p "$KCONFIG_PREFIX/door"
cat >"$KCONFIG_PREFIX/door/kconfig-python" <<'DOOR'
#!/bin/sh
venv="$(cd "${0%/*}/.." && pwd)" || exit 1
exec "$venv/bin/python" "$@"
DOOR
chmod 755 "$KCONFIG_PREFIX/door/kconfig-python"
