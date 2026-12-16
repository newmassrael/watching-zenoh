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
| Gap verdict and the state of a declaration sync | `reliable-gap-reconnect` `off` and `always`; the session's note of the peer's sync (begun, settled, last progress), read through a view | the values `until-declarations-synced` and `until-declarations-synced-when-begun`; the limits `DECLARATION_SYNC_RX_NO_PROGRESS_MS`, `DECLARATION_SYNC_RETRY_INTERVAL_MS`, `DECLARATION_SYNC_TX_NO_PROGRESS_MS` | session-core `declaration_sync.rs`, `sn.rs`, `multicast_rx.rs`, `drive.rs`, `lease.rs`, `session_actions.rs` (the note's bits `SYNC_ACCEPTED`, `SYNC_BEGUN`, `SYNC_QUIET` and `note_declaration_progress` leave with the item's own state), `replay_pacing.rs` (retry and no-progress), `limits.rs`, `caps.rs`; tests in capi-coop `gap_after_sync.rs`, `group.rs`, runtime-tokio `session_fsm_driver_loop.rs`, which move into the package's crate with the values (the quiet-window and the jump-before and jump-after cases), wz keeping the tests of `off` and `always` | `fn gap_verdict(sync: DeclarationSync) -> GapVerdict`, `const SYNC_WATCH: Option<SyncWatch>` (section 4 there) |
| Turn accounting of a paced sync | `declaration-sync-pacing` and its burst and interval | `declaration-sync-final-in-burst` `on` (the policy becomes `off` or `package`) | session-core `replay_pacing.rs`; test capi-coop `declaration_pace.rs` (`a_paced_link_counting_the_final_in_a_burst_is_told_it_alone_a_turn_later`, which moves with the value) | `fn final_counts_in_burst() -> bool` |
| Key names by a dictionary | every form of `key-wire-form` (`declared`, `shared`, `literal`, `on-use`) and the numbers a link's form is kept by; the per-endpoint choice of a form (`zext/key-ids/links`); the agreement of a dictionary per link at open, its refusals and the Init's digest; the reading of a received id by the agreed dictionary; the build-time table (`static-key-ids`) as a mechanism | which form a deployment runs and which keys its table holds: values of the package's profile (`zext/key-ids` in its documents, its session-profile row); the table of keys made at build time, today read from a list (`WZ_STATIC_KEY_IDS`, `wz_config.py --static-key-ids`), comes from the package's crate | the build-time table: session-core `static_key_ids.rs` and its generated `static_key_ids/*_generated.rs`; capi-coop `engine/push/put.rs`; `scripts/lib/wz_config.py` (`--static-key-ids`) | `const KEY_IDS: &[(u16, &str)] = &[]`, its Init digest a `const` |
| Liveliness interest without keys | `liveliness-interest-keyexprs` `ask` | `omit` | session-core `interest_build.rs`, `shared_key_ids.rs`, `policy.rs`; tests capi-coop `liveliness.rs`, `shared_key_ids.rs`, capi-pico `pico_defaults_on_the_wire.rs` | `fn liveliness_interest_asks_keys() -> bool` |
| Link tie order | `link-tie-order` `zid-number`; the tie rule itself (the link the lower zid dialled is kept) | `zid-bytes` | session-core `link_admission.rs`, `policy.rs`; capi-core `drive.rs`, `faces.rs`; runtime-coop `faces.rs`; router-core `router_forward/policy_tests.rs` | `fn zid_order(own: Zid, other: Zid) -> Option<Ordering>` |
| Retraction names | `retraction-naming` `none` and `declared` | `whole` | session-core `session_actions.rs`, `session_actions/bundle_tests.rs`; test capi-coop `shared_key_ids.rs` | `fn retraction_name(key: RetractedKey, out: &mut KeyText) -> Option<RetractionName>` |
| Takeover of a held link (new here) | `link-takeover` `keep-held`; the act of retiring a held link in favour of a new one, which wz performs on the item's answer | `retire-held` as the decision (the policy becomes `keep-held` or `package`), with the capability `link-takeover` that carries it | runtime-coop `faces.rs`; capi-coop `engine.rs`; session-core `policy.rs`; test capi-coop `listen.rs` | `fn takes_over(held: HeldLink) -> bool` (`false`), `HeldLink` a view of the held link (dialled or taken, established, its node's zid); policy `link-takeover` `keep-held` or `package` |
| A new link gated on history (new here) | the points a gate needs: a publisher's send to one link, and the end of a query that came over one link | the capability `link-history-gate`, its limits `MAX_GATED_PUBLISHERS` and `MAX_GATED_LINKS`, and `CONFIG_WZ_CAP_LINK_HISTORY_GATE=y` of the five `configs/profiles/host-peer-*.conf` | capi-coop `engine.rs`, `engine/history_gates.rs`, `engine/filter_scope.rs`, `engine/push/put.rs`, `engine/query.rs`; capi-c `advanced.rs`; capi-pico; headers `zext/memory.h`, `wz_capi_c.h` | `fn link_send_admits(link: GatedLink, state: &mut GateWord) -> bool` (`true`), `fn link_query_answered(link: GatedLink, state: &mut GateWord)`, `const GATED_ROWS: usize = 0`; a new policy `link-history-gate`, `off` or `package`; questions 1 and 2 |
| Link rules of an entity's set (new here) | the entity's set of links and the door that states it (`switch-doors`) | the capability `entity-link-rules`, its three readings and the table of registered peers | capi-coop `engine.rs`, `engine/link_sets.rs`; capi-pico `link_sets.rs`, `door_links.rs`, `get.rs`, `publication.rs`; headers `zext/links.h`, `zext/publication.h`, `zext/routing.h` | `fn link_admits(entity: EntityRule, link: LinkView, peer: PeerView) -> Option<bool>` (`None`: the set alone decides); a new policy `entity-link-rules`, `set` or `package`; question 2 |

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
3. **A dictionary made at build time.** The table `static-key-ids` builds is a table of values in the
   face's sense: `const KEY_IDS` in the package's crate, the build's table a `const` of it, and the
   Init's digest of it computed in a `const`. The agreement on the digest per link stays wz's: it is
   the negotiated dictionary of the 2026-12-15 ruling, which serves any dictionary.
4. **Key forms stay a mechanism** (coordinator, 2026-12-16): reading and writing each form, per
   session and per endpoint, stays in wz, each form with its basis (an upstream citation or the
   general use the protocol permits); which form a deployment runs and which keys its dictionary
   holds are values of the package's profile. So the key point is the build-time table alone.

Tests of the key forms stay with the forms. Their names say what the forms do in wz's words: the
three that named the profile were renamed when it left, and `a_key_longer_than_a_fixed_row_holds`
names a row of a table of fixed length, not the profile.

## 3. Values that stay, with their basis

| Value | Basis |
|---|---|
| `TX_NO_PROGRESS_WINDOW_US` default 5000000 | upstream: the whole wait of a blocking message, `commons/zenoh-config/src/defaults.rs` @ `wait_before_close: 5000000,`, so a session that states no window gives a message up when upstream would; the 1 s window a deployment runs is a row of its profile, and the link-policy rows R1 and R3 state it |
| `DECLARATION_SYNC_INTERVAL_MS` default 1 (declaration-sync lane, eb46863063) | upstream: none, neither zenoh-pico nor zenoh paces its declarations (the row's `[limit.pico]` reason, `[limit.upstream] zenoh = "none"`); use: the shortest wait a clock that counts in milliseconds makes, the same 1 ms as `crates/wz-runtime-coop/src/session_drive.rs` @ `pub const LOOK_US: u64 = 1_000;` |

## 4. Order and overlaps

- The face and the slot land first (the extension-points lane). Each move then starts from main.
- One move per point, in this order: the four with no state and no C ABI member (tie order,
  retraction names, the final in a burst, liveliness interest), then the build-time key table, then
  the gap verdict, then takeover, then the two with C ABI members once question 2 is decided.
- Material for the gap verdict: branch `coop-pacing-1215` holds three commits (7c1cd45810,
  2b407e85a4, b166e59515) that give the cooperative engine the watch on a stalled declaration
  sync, as the tokio engine has it. The move takes them by `git cherry-pick` and turns the window
  they read from `DECLARATION_SYNC_RX_NO_PROGRESS_MS` into `Package::SYNC_WATCH`.
- Overlaps: the gap verdict and the final in a burst are in the files of the declaration-sync lane
  (session-core `replay_pacing.rs`, `declaration_sync.rs`, capi-coop `engine.rs`); the history
  gate is in the send path (capi-coop `engine/push/put.rs`), shared with the send-path lanes. Each
  such move is announced to those lanes before it starts.
- Size: every capability above is off in the default build, and each policy that leaves a value is
  one value there, which holds no byte. So the default images shrink only where a move deletes code
  that the default build compiles; the four images are measured on each move and none may grow.
