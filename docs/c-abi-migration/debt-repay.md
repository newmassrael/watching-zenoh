# What the slot profile's builds still leave unread

Status: in progress, 2026-12-10.

The open residue of the repayment of `debt-session-core-unbuilt-combinations`,
`debt-runtime-coop-doc-links-default-form` and `debt-host-peer-advanced-comment-stale` (filed in
ledger round 4753; its steps D1 to D12 are built). Why each fix is the structure is the fixed
items' doc comments (`LentDeclaration` in `wz-session-core` `lent_control.rs`, the combinators of
`ext_admit.rs`); the leg that holds the class is Layer C1h's slot-profile arms in
`scripts/run-ci.sh` (`layer_c1h_arbitrary_subset_matrix`). What is read and left open:

- C1h's arm `session-slot,session-unicast,liveliness-token,codec-push,rx-push,codec-response,
  codec-response-final,rx-response,codec-request` stays `--lib`: an arm is added after the
  command it runs has been seen green, and its `--all-targets` form has not been.
- `session-slot,session-unicast,liveliness-token --all-targets` is not an arm for the same
  reason: whether the session's tests build in that small form was not read.
- No leg runs the slot profile's integration tests (`--all-targets` of `cargo test`); they may
  assume a wildcard dialect (`keyexpr-wildcard-single`, `keyexpr-wildcard-double`, default
  features the slot builds leave off), as two unit-test modules did.
- `pubsub::decode_isolation_tests` is gated on `storage-profile` and reads the owned Push and
  the heap registry, the shape the repayment gated on `alloc` elsewhere; no build of it reached
  it.
- The reduced-docs ledger (`scripts/lib/reduced_docs_ledger.txt`) keeps wz-runtime-coop's two
  `session_drive.rs` findings (a redundant explicit link target, `PoolStorage::owned`); they
  are not this class.
