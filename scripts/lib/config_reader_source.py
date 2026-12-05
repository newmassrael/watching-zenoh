#!/usr/bin/env python3
# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
"""Where the configuration reader's source is: the one path every gate that reads it names.

The reader of a node's configuration document (zenoh's JSON5 read into wz's typed form, the keys
wz honours, the policies a document's `zext` member resolves over) is
`crates/wz-open-plan/src/zenoh_config.rs`. Gates read that file as text: the honoured keys, the
layout pin, the deep-enable audit's probes, the policy creators. Each names it through this
constant, so a move of the file is one line here (and its twin in
`tools/wz-verify/wz-verify/src/pylib/config_reader_source.rs`).

A helper, not a gate: it has no command line, and its importers' selftests exercise it.
"""

# The reader's source, relative to the repository's root.
ZENOH_CONFIG_RS = "crates/wz-open-plan/src/zenoh_config.rs"
