# Router table limits

Status: design, 2026-12-08. The first four units (section 7) are built: the three declaration
planes, the future interests, the index of a numbering face's ids and the admin space leaf that
reads them.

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
| future interests | `ROUTER_MAX_INTERESTS` | second |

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

A face of a mesh region the peer hat or the client hat serves numbers its declarations, and the
node keeps the key of each (face, id) for a withdrawal that names only the id (`MeshDeclaredIds`).
That index is a table of its own: one key declared under ever new ids adds no (key, source) row
and an id each time. The plane's limit bounds it too, apart from the rows: a declaration that
would add an id past the limit is refused and counted as one that would add a row is, and an id
the face holds already is taken. The limit stays a count of declarations, and the index holds at
most as many ids as it states.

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

## 5. The interests

An interest that asks for declarations from now on (its future half) is kept by the router in a
store per kind it asks for (subscribers, queryables, tokens), so that a declaration learned later
is pushed to the face; `ROUTER_MAX_INTERESTS` bounds the rows of those stores together, one row per
kind an interest asks for, what the node hosts among them. An interest that would add rows past the
limit:

- is answered with its current half as any interest is: what the node holds now, then its
  `DeclareFinal`, the declarations carrying no id the face would keep;
- is not kept, so nothing declared later is pushed for it, and a gateway is asked only for its
  current half;
- is counted, and written to the log as a refused declaration is.

A future-only interest past the limit has no current half, so the face is sent nothing. A
current-only interest keeps no row and is never refused, nor is an interest with no target, which
no store keeps. An interest of an id the face holds already replaces its row; its final frees it.

## 6. The read

`FaceRouter::refused_declarations()` answers a `RefusedDeclarations` of three counts, one per
plane, and `FaceRouter::refused_interests()` the interests not kept, each only rising: what tells
an operator that a limit was reached.

A node that routes answers the same in its admin space, one leg per plane under
`@/<zid>/<whatami>/zext/limits/<plane>` (`subscriber`, `queryable`, `token` where the build keeps
the token tables, `interest`), each an `application/json` document:

```json
{"limit":64,"rows":3,"ids":1,"refused":0}
```

- `limit` is the number the node's limits state for the plane, `null` where they state none;
- `rows` is the rows the plane holds now (section 3), what the node hosts among them;
- `ids` is the ids the node keeps for the faces that number their declarations, which the same
  limit bounds; the interests plane keeps no such index and leaves it out;
- `refused` is the count above.

The leg is under the root of wz's own keys (`zext`, as the surface document is), because zenohd
bounds no such table and answers no such leg. It is built under `adminspace-router-linkstate`, the
router admin legs, off by default in the crates that carry them; the `zenoh` facade's node turns it
on with its other router admin legs. The surface document lists the leg for a router and a peer,
one item per plane, and a node whose session holds no router tables answers none. The legs are
answered by the answerer of every router admin leg (`answer_router_admin_query`), from the planes
its context carries (`AdminRouterCtx::limits`), so a host that answers the router legs cannot leave
the planes out: one whose session holds no router tables states none. The planes are read per GET
from a view of the tables (`RouterTableLimitsView`), so they are what the tables hold when the GET
arrives. The read permission refuses it as it refuses every admin leg.

## 7. Units

1. Built. The three declaration limits, the gate in `declare_subscriber`, `declare_queryable`,
   `declare_token` and the answered-token path, the per-plane counts and their read.
2. Built. `ROUTER_MAX_INTERESTS`, the gate in `respond_to_interest` (section 5) and its count.
3. Built. The index of a numbering face's ids (`MeshDeclaredIds`), held to the plane's limit apart
   from the rows (section 3), with a count per plane kept as it is written.
4. Built. The admin space leaf of section 6, answered by the hosts that hold a router's tables
   (the `zenoh` facade's node, the demo's router and peer).
5. What a face was told under a future interest (the declarations the store keeps per face so that
   a withdrawal is told under the same id) is as many as the declarations its interests matched,
   so it is bounded by the declaration limits times the faces, not by a limit of its own.

## 8. What the tests assert

In `router_forward.rs`'s tests, with each plane limited to two where the build lets a statement
choose it, and to the build's value otherwise:

- the subscriber past the limit is refused, counted, not held and not passed on to a peer, while each
  taken one is;
- a full router takes a redeclared id and a queryable whose completeness changed;
- the withdrawal of a refused id withdraws nothing; a withdrawal makes room, taken by the next;
- the limit counts every face and every mesh source, and a held source is no new row;
- the planes are limited and counted apart; the token plane, with a held id moved to another key;
- the default limits refuse nothing, and a fixed build states its capacity;
- a peer declaring one key under new ids is refused the id past the limit, takes an id it holds
  again, makes room by a retraction by id, and gives back every id when its face goes;
- an interest past the interest limit is answered with what is held and its final, and is not
  kept; a future-only one is sent nothing; a held id is kept again and a final makes room; an
  interest takes a row per kind it asks for; the default limits keep every interest;
- the view of the tables reports each plane as it stands when it is asked (the limit, the rows of
  a client and a peer, the peer's id, the refusal) and the interests kept and refused.

In `wz-admin`'s tests: the leg answers one document per plane with the bytes above, only the
planes a GET reaches, nothing when the read permission is off, and the manifest lists it for a
router and a peer and not for a client.
