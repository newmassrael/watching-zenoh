# Open questions of the size work

Questions the register's rows raise that no step answers, each with what was read and who answers
it. A question leaves this note when its answer lands, in the commit that lands it.

## 1. The peer case's zenoh-pico reference holds the query doors

In `pico-peer-coop`, wz's image links no get and no query: the case's wz features
(`os-host,link-udp,peer` of `wz-capi-pico`) do not turn on `wz-capi-coop/query`, so the
ledger's `doors/query-get` job reads 0 B for wz. zenoh-pico's side of the same case holds the
query and reply doors: 41 bodies, 825 B, in the explain report
read at `f4a5cf0e13` (`z_query_source_info` 88, `z_internal_reply_err_null` 62,
`z_reply_err_take` 57, `z_closure_query_drop` 47, `z_closure_reply_drop` 47,
`z_query_parameters` 45, and the closures' call and take). The ledger counted 807 B in that job
before. So the reference build of the peer case is built with Z_FEATURE_QUERY and
Z_FEATURE_QUERYABLE on while wz's image is not: the case compares two feature sets. The answer
is the size ledger's (`deploy/size_ledger.json`, the case's reference switches and
`scripts/lib/wz_config.py` `pico_reference`): either the reference turns them off, or wz's
case turns on what the reference holds. It moves the peer case's doors row by about 0.8 KB.

## 2. A store reason cites a path the size work moved

The atomic store's inventory entry `debt-sce-compiled-machines-m9-unmeasured` cites
`docs/win-budget/text.md` in its `reason`; the note is `docs/size/win-budget/text.md` since
the size documents moved under `docs/size/`. A reason changes only through the store's typed
primitives, so the landing that carries the move files it.
