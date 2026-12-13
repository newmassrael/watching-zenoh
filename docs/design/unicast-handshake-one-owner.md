# The unicast handshake: one owner per fact

The unicast establishment is held by three pieces of code. This note lists the facts of it that
more than one of them decides today, and the form in which each has one owner: the session machine
decides, the actions only effect what it decided, and the drive only reads the wire and feeds the
machine. Line numbers are those of `codec-size-1201` at `197ccf398c`.

## 1. The three pieces

- **The machine**, `sources/session/session_fsm_unicast.scxml` (generated into
  `session_fsm_unicast`): the states of the establishment, which event each takes, and the effect
  named on each step (`send_init_syn`, `send_open_syn`, `send_init_ack_with_cookie`,
  `send_open_ack`, `record_established_at`, the close reasons). Its header states one rule the
  rest of this note keeps: the host PRE-CLASSIFIES what the document cannot express (admission
  that depends on host state, no fallible guard), and injects an event only when it passes.
- **The actions**, `SessionActionsBinding` in `crates/wz-session-core/src/session_actions.rs`:
  the effects. `record_established_at` (L17372) runs `enter_established` (L5836: the stamp, the
  send limits, the held answer let go, the data gate opened).
- **The drive**, `crates/wz-session-core/src/drive.rs` (`read_control_in_place`,
  `decide_admitted` L409, `judge_handshake_step` L1084) and the receipt record
  `SessionLinkActions::observe_control` (`session_actions.rs` L9289): reads each control
  message, records what it carries, judges it against the step and pre-classifies it.

## 2. Facts with more than one owner

**F1 — which message the current step takes.** The machine says it by its transitions
(`init_ack.received` only in `SentInitSyn`, `open_ack.received` only in `GotInitAck`,
`init_syn.received` only in `AwaitingInitSyn`, `open_syn.received` only in `SentInitAck`). The
drive states it again, twice over: once as `awaited_in(state)` (L1137) for the stray judge, and
again as a separate `engine.get_current_state() == S::...` test in front of each pre-classifying
check of `decide_admitted` (InitAck caps and patch L540, InitSyn version L607, InitAck zid L936,
link admission L972 and L980, the bound announced on the Open L1023). Each restates one row of the
machine's table, and a new check has to know which row to restate.

**F2 — whether the session is established.** The step judge reads the machine's state
(`state == S::Established`, L1095). The receipt record, the close scope and the lease read the
link's stamp instead (`is_established()` = `established_at.is_some()`, L14190; the close scope at
L7397). The two part after `Established` is left: the stamp stays set through `Closing` and
`Closed` until `reset_for_reopen` clears it (L15872), and the close scope relies on that (a
re-dial window answers LINK).

**F3 — which peer facts the session holds.** `observe_control` records what a handshake message
carries (the peer's zid, role and sizing caps from an Init, the cookie, the Open's facts) when the
message is read, and `read_control_in_place` calls it BEFORE the step judge. A message the judge
then drops has already been recorded. Only the established case is guarded (L9300). Under
`handshake-stray-message = ignore`, an InitAck repeated while the initiator waits in `GotInitAck`
overwrites the zid and the caps the OpenSyn was built from and is then dropped; the policy's own
text says `ignore` "drops the message before anything is taken from it"
(`deploy/wz-config.toml`, `handshake-stray-message`). The record belongs to the step that takes
the message, not to its receipt.

**F4 — which message is awaited, kept a third time.** The actions held a flag
(`awaiting_open_ack`) set by the OpenSyn's send and cleared by the OpenAck's admission, which is the
machine's `GotInitAck` said again: that state's entry sends the OpenSyn and its one exit on a
message is the OpenAck. And past the judge, each check of `decide_admitted` still compared the
message with the awaited one, which the judge had already settled for every message but one no step
awaits.

No other fact of the establishment has two owners: the effects are the actions' alone, and
`enter_established`'s other callers are test doors of the hosts.

## 3. The one-owner form

1. **The step is computed once.** The drive asks the machine's state one question per message,
   which handshake message the current step takes, and every pre-classifying check keys on that
   answer instead of naming a state of its own (F1). The judge already guarantees the link between
   the two: a handshake message passes it only when it is the awaited one or arrives outside the
   establishment (`handshake_stray::judge`).
2. **The record follows the verdict.** What a handshake message carries is recorded only once the
   step judge has let it through (F3), in both reads (in place and copying), so a dropped message
   takes nothing and the policy's text holds.
3. **One reading of "established" per question.** A question about the step reads the machine;
   the stamp is a time (the lease's baseline) and the phase the close scope means by it. F2 is
   left as it is until a reader is found that asks the phase where it means the state; the note
   records the two meanings so that a new reader picks the right one.

None of this changes the machine's model: the pre-classification stays where the document puts it,
so no SCE claim is needed for these steps.

## 4. Steps

- **S1** (drive): one step verdict per control message in `decide_admitted`, the seven state tests
  replaced by it. Behaviour-equal; kept only if the library's text does not grow.
- **S2** (drive and actions): the receipt record after the step judge, in both reads; a test that
  a repeated InitAck under `ignore` leaves the peer's zid and caps as the step recorded them.
- **S4** (drive and actions): the judge takes every handshake message no step awaits (one that
  reaches an established session) and lets on only the one its step awaits, so no check after it
  names a step, and the actions' flag is gone (F4).
- **S3**: F2 stays documented, not changed, until a reader of the stamp is found to mean the state.

The sizes named for this item (`init_core` 717 B, `record_established_at` 557 B,
`send_init_ack_with_cookie` 524 B) are not duplicated decisions: `init_core` builds the link's
core, `record_established_at` holds `enter_established` inlined, and `send_init_ack_with_cookie`
stages the reflected extensions. They are measured, not restructured, by the steps above.
