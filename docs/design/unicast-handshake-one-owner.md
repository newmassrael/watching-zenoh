# One owner per fact of the unicast handshake

Status: reference, 2026-12-22.

The unicast establishment is held by three pieces of code; this note states which of them owns
each fact of it. The machine decides, the actions only effect what it decided, and the drive only
reads the wire and feeds the machine. What each piece does is in its own source and doc comments.

## 1. The three pieces

- **The machine**, `sources/session/session_fsm_unicast.scxml` (generated into
  `session_fsm_unicast`): the states of the establishment, which event each takes, and the effect
  named on each step (`send_init_syn`, `send_open_syn`, `send_init_ack_with_cookie`,
  `send_open_ack`, `record_established_at`, the close reasons). Its header states the rule the
  rest of this note keeps: the host PRE-CLASSIFIES what the document cannot express (admission
  that depends on host state, no fallible guard), and injects an event only when it passes.
- **The actions**, `SessionActionsBinding` in `crates/wz-session-core/src/session_actions.rs`:
  the effects. `record_established_at` runs `enter_established` (the stamp, the send limits, the
  held answer let go, the data gate opened).
- **The drive**, `crates/wz-session-core/src/drive.rs` (`read_control_in_place`,
  `decide_admitted`) and the receipt record `SessionLinkActions::observe_control`: reads each
  control message, judges it against the step (`link_step::judge`), records what it carries and
  pre-classifies it.

## 2. The one-owner form

1. **Which message the current step takes** is the machine's transitions alone. The step judge
   takes every handshake message no step awaits and lets on only the one its step awaits, so no
   pre-classifying check of `decide_admitted` names a state of its own, and the actions keep no
   flag of what is awaited.
2. **The record follows the verdict.** What a handshake message carries (the peer's zid, role and
   sizing caps, the cookie, the Open's facts) is recorded only once the step judge has let it
   through, in both reads (in place and copying), so a dropped message takes nothing and
   `handshake-stray-message = ignore` holds its text ("drops the message before anything is taken
   from it", `deploy/wz-config.toml`).
3. **Two readings of "established", each for its own question.** A question about the step reads
   the machine's state (`state == S::Established`). The link's stamp (`is_established()`,
   `established_at.is_some()`) is a time, the lease's baseline, and the phase the close scope means
   by it: it stays set through `Closing` and `Closed` until `reset_for_reopen` clears it, and the
   close scope relies on that (a re-dial window answers LINK). The two are left apart until a
   reader of the stamp is found to mean the state; a new reader picks the one its question asks.

None of this changes the machine's model: the pre-classification stays where the document puts it,
so no SCE claim is needed for it.
