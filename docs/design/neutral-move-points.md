# Moving the values of one comparison target out of wz, point by point

The neutral-basis audit (`docs/design/neutral-basis.md`) classes some values and behaviours of wz
`target`: their only basis is one comparison target. Each leaves wz through an extension point of
`docs/design/package-extension-points.md` (the face, its `Package` trait, a policy value
`package` that a session's profile selects). That note's section 4 names the points; this one
states, for each, what stays in wz as a general mechanism, what leaves, where wz reads it today, and
what a move must settle before it starts. One move is one step of that note's section 10: the
item's signature fixed, `package` added to the policy, the leaving value deleted with its code,
limits, configuration lines and owed rows, and the item read where that code was.

The profile `fixed-keys` was no point: it was a profile, and it left whole, its rows now a row of the
package's session-profile file (`CONFIG_WZ_SESSION_PROFILES_FILE`), with the document that argued
its values.

## 1. The points

"Readers" are the files that read the leaving value today, outside generated files and the
conformance vectors, which `scripts/lib/wz_config.py --write` rewrites.

| Point | Stays in wz | Leaves wz | Readers today | `Package` item |
|---|---|---|---|---|
| Gap verdict and the state of a declaration sync | `reliable-gap-reconnect` `off` and `always`; the session's note of the peer's sync (begun, settled, last progress), read through a view | the values `until-declarations-synced` and `until-declarations-synced-when-begun`; the limits `DECLARATION_SYNC_RX_NO_PROGRESS_MS`, `DECLARATION_SYNC_RETRY_INTERVAL_MS`, `DECLARATION_SYNC_TX_NO_PROGRESS_MS` | session-core `declaration_sync.rs`, `sn.rs`, `multicast_rx.rs`, `drive.rs`, `lease.rs`, `session_actions.rs`, `replay_pacing.rs` (retry and no-progress), `limits.rs`, `caps.rs`; tests in capi-coop `gap_after_sync.rs`, `group.rs`, runtime-tokio `session_fsm_driver_loop.rs` | `fn gap_verdict(sync: DeclarationSync) -> GapVerdict`, `const SYNC_WATCH: Option<SyncWatch>` (section 4 there) |
| Turn accounting of a paced sync | `declaration-sync-pacing` and its burst and interval | `declaration-sync-final-in-burst` `on` (the policy becomes `off` or `package`) | session-core `replay_pacing.rs`; test capi-coop `declaration_pace.rs` | `fn final_counts_in_burst() -> bool` |
| Key names by a dictionary | `key-wire-form` `declared`, `literal`, `on-use`; the per-endpoint choice of a form (`zext/key-ids/links`), whose values become the policy's; the agreement of a dictionary per link at open and its refusals; the reading of a received id by the agreed dictionary | `key-wire-form` `shared`; the capabilities `shared-key-ids` and `static-key-ids` and the dictionary they carry; the limits `MAX_SHARED_KEY_IDS` and `LINK_NOTED_REQUESTS`; the `zext/key-ids` dictionary member; the numbers a link's key form is kept by (`KEY_WIRE_BY_KEY`, `KEY_WIRE_DECLARED`, `KEY_WIRE_LITERAL`, on branch `int-a-1214`, not on main), where they would carry `shared`; `CONFIG_WZ_CAP_SHARED_KEY_IDS=y` of the five `configs/profiles/host-peer-*.conf` | session-core `shared_key_ids.rs`, `static_key_ids.rs`, `wireexpr_resolve.rs`, `limits.rs`; capi-pico `key_ids.rs`, `config*.rs`, `session.rs`; capi-coop `engine.rs`, `engine/direct.rs`, `engine/registry.rs`, `engine/push/put.rs`, `engine/replay.rs`; capi-c `config.rs`, `session/coop_engine.rs`; router-core `router_forward/face_key_form.rs`; capi-core `faces.rs` | `fn key_name(key, ids: KeyIds) -> Option<KeyName>`, `const MAX_KEY_IDS: usize`; and, for a dictionary made at build time, a table `const KEY_IDS: &[(u16, &str)]` (proposed, section 2) |
| Liveliness interest without keys | `liveliness-interest-keyexprs` `ask` | `omit` | session-core `interest_build.rs`, `shared_key_ids.rs`, `policy.rs`; tests capi-coop `liveliness.rs`, `shared_key_ids.rs`, capi-pico `pico_defaults_on_the_wire.rs` | `fn liveliness_interest_asks_keys() -> bool` |
| Link tie order | `link-tie-order` `zid-number`; the tie rule itself (the link the lower zid dialled is kept) | `zid-bytes` | session-core `link_admission.rs`, `policy.rs`; capi-core `drive.rs`, `faces.rs`; runtime-coop `faces.rs`; router-core `router_forward/policy_tests.rs` | `fn zid_order(own: Zid, other: Zid) -> Option<Ordering>` |
| Retraction names | `retraction-naming` `none` and `declared` | `whole` | session-core `session_actions.rs`, `session_actions/bundle_tests.rs`; test capi-coop `shared_key_ids.rs` | `fn retraction_name(key: RetractedKey, out: &mut KeyText) -> Option<RetractionName>` |
| Takeover of a held link (new here) | `link-takeover` `keep-held`; the act of retiring a held link in favour of a new one, which wz performs on the item's answer | `retire-held` as the decision (the policy becomes `keep-held` or `package`), with the capability `link-takeover` that carries it | runtime-coop `faces.rs`; capi-coop `engine.rs`; session-core `policy.rs`; test capi-coop `listen.rs` | proposed `fn takes_over(held: HeldLink) -> bool` (`false`), `HeldLink` a view of the held link (dialled or taken, established, its node's zid) |
| A new link gated on history (new here) | the points a gate needs: a publisher's send to one link, and the end of a query that came over one link | the capability `link-history-gate`, its limits `MAX_GATED_PUBLISHERS` and `MAX_GATED_LINKS`, and `CONFIG_WZ_CAP_LINK_HISTORY_GATE=y` of the five `configs/profiles/host-peer-*.conf` | capi-coop `engine.rs`, `engine/history_gates.rs`, `engine/filter_scope.rs`, `engine/push/put.rs`, `engine/query.rs`; capi-c `advanced.rs`; capi-pico; headers `zext/memory.h`, `wz_capi_c.h` | proposed `fn link_send_admits(link: GatedLink, state: &mut GateWord) -> bool` and `fn link_query_answered(link: GatedLink, state: &mut GateWord)`; open questions 1 and 2 |
| Link rules of an entity's set (new here) | the entity's set of links and the door that states it (`switch-doors`) | the capability `entity-link-rules`, its three readings and the table of registered peers | capi-coop `engine.rs`, `engine/link_sets.rs`; capi-pico `link_sets.rs`, `door_links.rs`, `get.rs`, `publication.rs`; headers `zext/links.h`, `zext/publication.h`, `zext/routing.h` | proposed `fn link_admits(entity: EntityRule, link: LinkView, peer: PeerView) -> Option<bool>` (`None`: the set alone decides); open question 2 |

## 2. What a move must settle first

1. **A hook that keeps state.** The face's hooks take no receiver and allocate nothing, so a
   behaviour that remembers something per link (the history gate: which links have had their
   query answered) needs its memory from the caller. Proposed: a face type `GateWord` (a small
   fixed array the caller owns per row), and wz keeps the table of rows, its size a `const` of the
   package (`const GATED_ROWS: usize = 0`), so a build without the package has no row.
2. **Members of a C ABI that select a leaving behaviour.** `link_history_ms` of
   `zext/memory.h` and `wz_capi_c.h`, and `link_rule` with `ZEXT_LINK_RULE_*` of `zext/links.h`,
   `zext/publication.h` and `zext/routing.h`, are members of wz-own families. Either they stay as
   a value wz hands the item without reading it (the family keeps its revision), or they leave (a
   major of each family). Proposed: they stay as opaque values handed to the item, since a member
   removed breaks every program compiled against the header, while one whose meaning the package
   gives breaks none built without the package.
3. **A dictionary made at build time.** `static-key-ids` builds a table from a list
   (`WZ_STATIC_KEY_IDS`). That is a table of differences in the face's sense: `const KEY_IDS` in
   the package's crate, the build's table a `const` of it, and the Init's digest of it computed in
   a `const`. The agreement on the digest per link stays wz's: it is the negotiated dictionary of
   the 2026-12-15 ruling, which serves any dictionary.
4. **Per-endpoint forms.** The audit puts the per-link form table in the package. It is kept here:
   choosing a form per endpoint serves any mix of peers, and once `shared` leaves, an endpoint's
   value is one of the policy's, `package` among them.

## 3. Order and overlaps

- The face and the slot land first (the extension-points lane). Each move then starts from main.
- One move per point, in this order: the four with no state and no C ABI member (tie order,
  retraction names, the final in a burst, liveliness interest), then key names (the largest), then
  the gap verdict, then takeover, then the two with C ABI members once question 2 is decided.
- Overlaps: the gap verdict and the final in a burst are in the files of the declaration-sync lane
  (session-core `replay_pacing.rs`, `declaration_sync.rs`, capi-coop `engine.rs`); the history
  gate is in the send path (capi-coop `engine/push/put.rs`), shared with the send-path lanes. Each
  such move is announced to those lanes before it starts.
- Size: every capability above is off in the default build, and each policy that leaves a value is
  one value there, which holds no byte. So the default images shrink only where a move deletes code
  that the default build compiles; the four images are measured on each move and none may grow.
