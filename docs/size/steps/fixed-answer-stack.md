# The stack of a reply on the client without a heap (replacement QF)

Status: 2026-12-24. QF-1 and QF-2 on their branch, lane `zstack-1224`; QF-3 and QF-4 are lane
`s2stack-1222`'s. Kind: a structural replacement, judged at its completion (section 6). Figures are
marked **M** where the stack gate read them off the hosted image at `05cd8a1ac35`, and **E** where
they are estimated from those frames.

## 0. The cell

`zephyr-client-fixed` answers a query on the stack that read it. The bound of that stack, as
`scripts/lib/stack_bound_gate.py` derives it, is 4,112 B **M** against a limit of 2,928 B (three
quarters of a stack of 3,904 B). Neither the stack nor the limit is raised. The bound may rise
before it falls: at that reading the write of a run of bytes and a sink's step were not followed.

## 1. zenoh-pico 1.10.2 and the compared stack: where a reply leaves

| | where the callback is called | where the reply leaves |
|---|---|---|
| zenoh-pico | on the receive's stack: `_z_unicast_handle_frame` decodes one message at a time and hands it (`_Z_RETURN_IF_ERR(_z_handle_network_message(&ztu->_common, &curr_nmsg, &peer->common));`), `_z_trigger_queryables` calls the queryable (`qle_info->_callback(&query, qle_info->_arg);`) | inside the callback: `_z_send_reply` sends (`_z_send_n_msg`), and the transport writes the link at once unless batching holds it; a refusal is given to the caller (`_Z_ERR_TRANSPORT_TX_FAILED`) |
| zenoh 1.10.2 | on the receive task | the callback puts the reply in the transmission queue; another task writes the link |

The frames of zenoh-pico's receive under the callback are read, with their bytes, in
`docs/size/steps/session2-stack.md` section 1: 1,848 B, and the reply's 896 B, of another build.

## 2. The structure

What is put off is the query, not its reply. The walk stops before a Request, which every sink's
walk already does; the receive returns; then the callback is called, over what the Request asks and
over the input buffer the link still holds. The reply is written and sent inside the callback, as
now, so its order, the failure its replier is answered and the bytes on the wire do not change.

Two others were weighed and not taken:

- the reply written in the send's buffer and the link written later takes at most 1,040 B **E**; a
  second reply, or a full buffer, is written under the callback anyway, so the bound keeps it;
- the reply copied and sent later holds a key and a payload in RAM and bounds how many replies a
  callback makes.

## 3. The steps

| step | change | deletes | bound |
|---|---|---|---:|
| QF-1 | a reply's parts lent from the queryable to the link's writer (`&ReplyParts`); the wire's form and the Err in a reply's place read off them (`WireReply`) | `send_err_in_place`; the copy of `ReplyParts` in `stage_reply`, `send_reply_parts`, `ReplyPass` and `ResponseWriter` | -288 **E** |
| QF-2 | what a Request asks held as its own parts and ranges of the frame (`RequestAsk`), dispatched with no view of it (`QueryPeer::dispatch_ask`) | `dispatch_lent`, `fire_lent_query`, `Fallback`, `LentQuery`, and the pass-through `in_frame` | 0; it prepares QF-3 |
| QF-3 | the ask written outside the lend, and dispatched once `lend_view` returned | the view of a Request, the observer's frame and `dispatch_record`'s under the callback | -688 to -768 **E** |
| QF-4 | a Request lent once the receive returned, in a build whose link keeps its input | `receive`, `pass_over_records` and `walk_lent` under the callback | -488 to -552 **E** |

4,112 B less all four is 2,504 to 2,648 B **E**, under the limit. QF-3 and QF-4 are both needed.
QF-4 writes where the walk stopped in a value the session already holds, so no step adds RAM.

## 4. What is left

The read of a Request is the next bound: about 3,840 B **E**, about 3,352 B after QF-4. The codec's
view of a chain with kept entries is made twice by the generated reader; the generator writing it
in place takes about 344 B **E**, and `lend_view` owes the last 80 B.

## 5. Tests

- QF-1, `wz-session-core`: `the_wire_form_read_in_place_is_the_copied_one`,
  `a_build_without_errs_has_none_in_a_replys_place`.
- QF-2, `wz-session-core`: `what_a_request_asks_outlives_the_view_it_was_read_by`.

## 6. Completion

- the bound of `zephyr-client-fixed` at or under 2,928 B, read by the gate on the hosted image;
- none of the bodies section 3 deletes left, and no second path beside the new one;
- RAM not grown, and none of the four images larger than at `9abbb2846805`.
