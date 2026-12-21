# The C header of a node's session

Status: reference, 2026-12-17.

A node declaration (docs/target-build-contract.md section 5b) states what a node holds: its
endpoints, its entities, its limits and policies, whether its key set is closed. wz_node.py turns it
into a Rust node. A C program over the pico ABI has no such node: its session is a config, and what
that config takes of memory is the library's answer. `wz_node.py --emit-c` writes the header that
carries the one to the other.

## 1. What the header states

- the config: the mode, the locators to dial, the locator to listen on, and the document of the
  limits and policies a session reads when it opens and of the group it joins beside the port it
  listens on (`zext/groups`);
- each link's settings apart from the session's, for an endpoint that states the width of its
  sequence numbers or a group that states its keepalives in a lease, handed with the endpoint to
  `zext_config_set_link_settings` after the document;
- what the node declares (entities, dials, accepts, group members), each asserted against the limit
  it is a row of, and each limit the node states;
- the memory its session asks: the block of an open, the region that holds it, the pools of the
  library's objects;
- static storage for the region, and the closed key set's tables, in the one translation unit that
  defines `WZ_NODE_<ID>_DEFINE`.

A declaration a C session's config has no words for (a peer held by its zid, a control channel, an
identity, a group's ttl) is refused by name. Nothing is left out of the header in silence.

## 2. Where the sizes come from

The sizes are never reckoned by the script. They are read in one of two ways:

- `--library`: the library is loaded on this host and asked `zext_config_get_plan` for the config the
  header states, made as the program makes it. The answer is what `z_open` would ask, and a plan with
  a violation is refused with each limit's words.
- `--record`: the library of another target, which nothing here runs, carries its build's plan in the
  section `.wz_plan_record` (crates/wz-capi-pico/src/config_plan/record.rs): the regions the build
  lays sessions out in, by the stack, the dials, the listens and the groups of a session each admits.
  The script takes the first region over the host's links that admits the node's session, as the open
  does. A session no region admits is laid out from its config at the open, so it is refused here and
  asks for `--library`.

Under a record the document can only lower a limit the region was laid out for, so each limit the
document states is asserted equal to the build's.

## 3. What holds the header to a build

The `config.h` a build's programs are compiled against states each limit at the value of that build,
`ZEXT_LIMIT_<ID>` (`wz_config.py --pico-config-h`). The header's assertions read those, so a program
that takes the header with another build's `config.h` fails as it compiles, at the limit. They are
numbers of one build and no part of the ABI: the baseline gate leaves them out
(scripts/lib/capi_abi_baseline_gate.py).

`crates/wz-capi-pico/tests/c/pico_node_header.c` is the proof: compiled over a header written from the
library it links, it makes the header's config over the header's storage and holds each size to that
library's plan.
