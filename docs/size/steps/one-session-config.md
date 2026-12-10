# One session config, borrowed by each link (cfg-L1)

Status: design, 2026-12-10. Step **cfg-L1** of the register (`deploy/size_register.toml`), owner
sessionsback, after rem-U1. Families `open-close` and `peers`: the making of a link's session.

## 1. The reading

`size_ledger_gate.py --explain --lines` of pico-client-coop-nostd at `bdeb1a7968`:
`place_link_session` (`engine/direct.rs`) is 2,118 B, one instance, the one place the engine
makes a link's session. No part of it is a second path of the same work; its largest parts:

| part | B | lines |
|---|---:|---|
| the session's two halves written in the face's row | about 475 | `session_actions.rs` `build_placed`, `init_link`, `init_core` (`write_fields!`) |
| the wire's building | about 320 | `transport/state.rs` `place_wire`, `build_wire` |
| the parts placed in the face's site | about 306 | `faces.rs` `SitePlacing::fill` and the link's record |
| the link's parameters | about 258 | `engine.rs` `link_params` |
| the link's facts | about 170 | `link_facts.rs` `FactWords::place` |

`link_params` builds a `SessionInitParams` for each link out of the session's config, field by
field (the role, the zid, the resolutions, the batch, the lease, the keep-alive, the queues, the
policy, the limits, the outbound key gate), and `init_core` moves it into the link's core
(`SessionCore::params`). So every link holds a copy of values that are the session's and never
differ from link to link, both as code at each making and as memory in each link's row. Only a few
fields are the link's own: the attempt's cookie key, the initial sequence number, the cookie, the
region its handshake named.

## 2. The structure

The session's values are one `SessionConfig`. The runtime makes it once at the open and holds it
for the session's life. A link's core holds a lend of it, and its own params keep only the link's
fields. On the cooperative engine the lend points at the engine's fixed place, which outlives every
link, the same way a link's due word is lent (`DueLend`). A runtime whose cores can outlive their
engine holds the config by its shared handle instead.

Every read of a link's parameters in `wz-session-core` (about 120 reads of `params`) goes through
one view type: the session's part by reference, the link's part by value. That makes the change
mechanical, and no read can reach the config another way. What goes is the copy, not any field:
the link sees the same values, read where the session keeps them.

## 3. Estimate and tests

Estimate: client -250 to -450 B of text, from `link_params`'s fields and their move into the core,
with each read becoming a load through the lend. The api twin saves more, since every role makes
links. RAM falls by the session part's size for each link held.

Tests:
- Two links of one session read the same config (one place).
- A link's cookie key is drawn for each attempt.
- Each value the view gives equals what the copy gave. This turns red if a field is read from the
  link's default instead of the session's value.
- A build where the cores hold the shared handle passes the same tests.
