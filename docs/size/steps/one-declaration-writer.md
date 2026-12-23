# One writer of every declaration a session sends (one-declaration-writer)

Status: 2026-12-17, lane pp-send. Step DW-A (section 3) landed; its group's replies (DW-B's
first part, section 5) landed with it. The rest of DW-B is built on `pp-dwb2r2-1217`: no owned
or borrowed declaration builder is left beside the writer. DW-N (section 4) waits on SR23.
DW-A measured against its base: pico-client-coop-nostd +80 B, pico-api-coop-nostd +88 B,
pico-default -1,064 B, the all-doors library +96 B; its row in `deploy/size-steps/register` holds
the two ledger cases.

## 1. The reading

A session wrote a declaration it originates in one of two bodies, chosen by the build's form:

- a session with no allocator, or a lend-only one (`tx-lend-only`), wrote it from its parts
  through the borrowed writer of `lent_control` (`LentDeclaration`, `dispatch_written`), straight
  into the slot its link lends;
- every other session (the heap form) built the owned message (`declare_build::build_declare_*`,
  each key copied into a `String` by `codec_owned::owned_string`), and handed it to the owned send
  (`dispatch_declare`, `owned_send::declare`), which encoded it and dropped it.

So every kind of declaration, its retraction, its answer to an interest and its replay to a new
peer had two bodies, and a heap form paid a heap block per key for a message it only encoded. The
two bodies had also drifted apart: a retraction of the heap form was not asked of the link's egress
gate, which the lend-only one was, and the heap form's replay of a keyexpr built with the zero id
panicked where the lend-only form has no such path.

zenoh-pico writes each declaration once, from its parts, through one encoder
(`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_send_declare(_z_session_t *zn,`,
`vendor/zenoh-pico/src/protocol/codec/declarations.c` @ `z_result_t _z_declaration_encode(`);
the owned message is not a step of the send.

## 2. The target

Every declaration a session originates is written from its parts by the one writer of
`lent_control`, in every form: one body per kind, the heap form included. No owned declaration is
built to be sent. The owned builders of `declare_build` stay only where an owned message is the
thing wanted (a router's forwarded change, a tool's decoded record) until step DW-B, which moves
those to the lent pieces too and deletes the builders.

A routing namespace rewrites the key of each declaration on its way out by prefixing it. Written
from its parts, that is a key of two pieces, the namespace and the session's key, which the writer
writes one after the other under one length. The generated text type holds one piece, so the
namespace path waits on SCE request SR23 (a text of N pieces, its length their sum, its bytes
written in order); a key composed into a room of the session's would be a copy the request makes
needless, so none is built in the meantime (section 4).

## 3. Step DW-A: one writer for the session's own declarations

Built on `pp-send-1217`. Every send below writes from parts in every form; where a namespace
decorates the key (`rewrites_originated_keys`), the owned body it had is kept unchanged (DW-N).

Deleted bodies (the heap form's owned sends in `session_actions`):

- `send_declare_from_parts`, which built the owned answer to ask a policy of it: the answer is
  asked by the facts of its parts (`answer_refused`, `JudgedFacts::of_sent`);
- the heap variants of the four answers to an interest (token, final, subscriber, queryable); the
  token and final answers are one body with the form that has no allocator;
- the owned path of `emit_declare_keyexpr`;
- the heap branch of `send_declare_entity_in` and the heap arms of `send_declare_subscriber`,
  `send_declare_queryable` and `send_declare_token` (`send_owned_declaration` now exists only
  under `routing-namespace`);
- the heap branch of `send_undeclare_entity`; a retraction is written by one body,
  `write_retraction`, which the live retraction and the retraction owed for room share;
- the owned bodies of `retract_subscriber`, `retract_queryable`, `retract_token` and the owned arm
  of `send_undeclare_kexpr`;
- the four owned builds of `send_retraction_of` and of `replay_one_entry`.

The writer's gates no longer name the form: `LentDeclaration`, `WrittenDeclaration`,
`dispatch_written` and `dispatch_declare_lent` exist wherever a declaration plane does.

Two defects of ours are fixed by it, both a body that differed between forms:

- a retraction of the heap form is now asked of the link's egress gate, as the lend-only form's
  always was;
- a replayed keyexpr entry with the zero id is refused (`SendDeclareError::ReservedMappingIdZero`)
  where the heap form's builder panicked.

Tests (`session_actions::bundle_tests::room_ask`): `a_replayed_declaration_is_written_from_its_parts`
(each kind replayed is the owned declaration's bytes, a complete queryable complete, the zero id
refused) and `an_answer_is_judged_by_the_facts_of_its_parts` (the arm and the literal key the gate
of replies is asked, nothing written when it refuses, the owned answer's bytes when it admits).

## 4. Step DW-N: the namespace's declarations from their parts

After SR23's pin: the namespace's prefix is the first piece of the key the writer writes, and the
owned bodies kept by DW-A for a decorating namespace are deleted (`send_owned_declaration`, the
namespace arms of the four answers, of `emit_declare_keyexpr`, of the queryable's retraction and
of the replay, `namespace_egress_declare` with them).

## 5. Step DW-B: no owned declaration builder

After DW-A lands, on a branch of its own:

- the router's forwarding lines (`wz-router-core`, `router_forward` and its interest answers)
  carry the lent pieces of a declaration, not an owned `Declare`;
- every owned builder of `declare_build` is deleted, and their calls in `wz-capi-coop`,
  `wz-capi-core` and `wz-session-core` (the group's sends and answers, the peer tables);
  so are the token responder's borrowed replies (`declare::local_token::build_token_reply`,
  `build_final_reply`), which only tests still called beside the writer's `TokenReply` and
  `FinalReply`, and the lent declaration functions of `lent_control`; the tests hold the writer
  to a peer's declarations (`wz-session-core-test-support`) and to zenoh-pico's bytes;
  the group's answers to an Interest stay below the face's push that step G0-L lifts the link's
  writers above (`docs/size/steps/group-one-face.md`), so their owned build
  (`MulticastReply::owned`, `DeclarationReply::owned`) is this step's, not G0's;
- the builders the leaving engine (`wz-runtime-tokio`) still calls move into that crate until its
  exit lane deletes it, and nothing else of it is touched; the copy
  (`crates/wz-runtime-tokio/src/owned_declare.rs`) is not a second path beside the writer at
  the verdict: no other crate calls it, none of the four measured images links that engine,
  and the engine's exit lane deletes it with the crate, not kept as a body of its own;
- the peer tables' hand-over to the router is a relay of the peer's declarations, built with
  `declare-relay` as the router's own relays are;
- the tools (`wz-capture`, `wz-capi-dissect`, `wz-analyze`) keep the owned types and make them by
  reading the lent writer's bytes.

The router keeps its owned `Declare`: it reads every declaration it receives as one, and a
declaration it sends is made the same way, read from the bytes the one writer writes, not built by
a second body. Its egress (numbering, the interceptors, the face's key names, the held lane, the
shared-memory relay) takes owned messages of every kind; carrying lent or written messages through
it is a replacement of that whole egress, not of the declarations, and is a step of its own
(`router-egress-one-form`, not started, judged on the all-doors library against the zenoh router).

## 6. Verification

The main session's: the lanes of the merged branch (`scripts/verify-once.sh`) and the size verdict
of the four images and the host form against the step's base.
