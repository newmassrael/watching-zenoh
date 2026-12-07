# Router table limits

Status: design, 2026-12-08. The first unit (section 6) is built: the three declaration planes. The
interests are the second unit.

## 1. What is bounded, and why

A node that routes keeps a row for every declaration its faces make: each subscriber, queryable and
liveliness token a client declared under its id, and each source a mesh neighbour announced under a
key. zenoh's router bounds none of them: a broker hat holds each face's declarations in a map that
grows with each one (`zenoh/src/net/routing/hat/broker/mod.rs` @
`remote_subs: HashMap<SubscriberId, Arc<Resource>>,`), and the same for `remote_qabls` and
`remote_tokens`. A remote that declares without end fills the router's memory, and the router has no
number to hold an MCU build's tables to.

wz states one limit per table. Past it the declaration is refused and the refusal is counted; nothing
is dropped silently. The default keeps zenohd's behaviour.

| Table | Limit | Unit |
|---|---|---|
| faces | `MAX_FACES` (no new limit) | built: the face table is filled only after the link is admitted, and admission holds `MAX_FACES` (`link_admission::admitted_links`) |
| subscribers | `ROUTER_MAX_SUBSCRIBERS` | first |
| queryables | `ROUTER_MAX_QUERYABLES` | first |
| liveliness tokens | `ROUTER_MAX_TOKENS` | first |
| interests | `ROUTER_MAX_INTERESTS` | second |

## 2. The limits

Each is a `[[limit]]` row of `deploy/wz-config.toml`, generated into `caps`, `SessionLimits`
(`router_max_subscribers()` and its `select_` twin), Kconfig (`WZ_LIMIT_ROUTER_MAX_*`) and the
schema, as `MAX_FACES` is. Each is a `bound` driven by the remote, with `storage = "both"`:

- A build whose tables grow (the AP and host builds, the heap profile) holds no number unless the
  node's limits state one: the default is `Quota::UNBOUNDED`, which is zenohd's behaviour. An
  operator states a number per node, through the config document or `SessionLimits`.
- A build whose tables are fixed holds as many rows as the build states (Kconfig, default 64), and the
  default is that capacity. Such a table is a `map<K, V>[N]` with `N` the build constant, the form
  section 7.4 of `docs/zenoh-logic-as-sce-kinds.md` accepts. No MCU build carries the router today
  (the `router` feature needs `std`), so the fixed form is stated here and in the generated domain,
  and is built with the router's first MCU build.

## 3. What a row is

One limit bounds a plane across every hat of the node:

- a broker hat's row is a (face, id) pair, what the node hosts among them (its own face's
  declarations are written without passing the gate, and are counted);
- a mesh hat's row is a (key, source) pair.

A declaration that changes an existing row is not a new row and is always taken: an id the face
holds already (a queryable whose completeness changed, a token moved to another key), or a source a
mesh hat holds under the key already, whatever face brought it.

## 4. The gate

The router resolves a declaration to its key and hat, then asks whether it would add a row to a
plane holding as many rows as the limit states (`admits_declaration` in
`crates/wz-router-core/src/router_forward.rs`). A refused declaration is:

- counted, per plane;
- written to the log at the first refusal and at each doubling of the count, so a face that keeps
  declaring past the limit does not flood the log;
- neither held nor passed on to any other face, so no route and no advertisement rests on it;
- not answered: zenoh's declaration has no refusal message, and the session core refuses a
  declaration past `MAX_REMOTE_DECLS` the same way. Its withdrawal finds nothing and changes
  nothing.

A row freed by a withdrawal or a face's close is room for the next declaration.

## 5. The read

`FaceRouter::refused_declarations()` answers a `RefusedDeclarations` of three counts, one per
plane, each only rising: what tells an operator that a limit was reached. A leaf of the router's
admin space carrying it is a later step; the counts are what it will read.

## 6. Units

1. Built. The three declaration limits, the gate in `declare_subscriber`, `declare_queryable`,
   `declare_token` and the answered-token path, the per-plane counts and their read.
2. `ROUTER_MAX_INTERESTS`. A current-and-future interest past the limit gets its current answer and
   its `DeclareFinal`, and its future row is not stored and is counted; a current-only interest stores
   no row and is never refused.
3. The index a numbered mesh face's ids keep for an id-only withdrawal (`MeshDeclaredIds`): a peer
   that declares a key the hat holds under a new id adds an index entry and no table row, so the
   index is not bounded by section 3's rows. Its bound is a step of its own.
4. The admin space leaf of section 5.

## 7. What the tests assert

In `router_forward.rs`'s tests, with each plane limited to two where the build lets a statement
choose it, and to the build's value otherwise:

- the subscriber past the limit is refused, counted, not held and not passed on to a peer, while each
  taken one is;
- a full router takes a redeclared id and a queryable whose completeness changed;
- the withdrawal of a refused id withdraws nothing; a withdrawal makes room, taken by the next;
- the limit counts every face and every mesh source, and a held source is no new row;
- the planes are limited and counted apart; the token plane, with a held id moved to another key;
- the default limits refuse nothing, and a fixed build states its capacity.
