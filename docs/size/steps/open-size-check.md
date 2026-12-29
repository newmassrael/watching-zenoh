# The Open counted against the batch size a peer states

Status: not started, 2026-12-28.

A debt of the fix that refuses a peer whose stated batch cannot hold the Open it is owed (commit
`b69aa0e2bc8`). The fix is judged on correctness and stays; this step takes its bytes back.

## 1. What the fix added

Read by `scripts/size-verdict.sh` of that commit against its base.

| image | bytes | where |
|---|---:|---|
| `nostd` | +256 | `drive::read_control_in_place`, +249 |
| `pdef`, `api` | +416 each | three bodies of `SessionLinkActions` that take a handshake message, +378, +248 and +245, a fourth +127; `drive::read_control_in_place`, 608 fewer |

The Open is counted by its own writer: `SessionLinkActions::peer_batch_holds_session` runs
`handshake_encode::encode_open_head_into` over `Layout::count`, inside the admission of the Init. So
the image holds that writer twice: once where the Open is written, over a buffer, and once here,
over a count.

## 2. OSC-1

The first question is whether the count and the write can be one body. Two ways, in this order:

- The Open's writer is compiled over one kind of layout, a buffer that may be absent and always
  counts, and both callers call it. The writer then stays out of line and the admission holds a call
  and a comparison.
- An opener writes its Open in the turn that takes the InitAck, so its writer can be handed the
  peer's size as the room it has and refuse there. An acceptor's OpenAck is a later message, so it
  still asks at the Init: this way alone leaves the count in an image that listens.

What the step must keep: the Init is refused before anything is written for it, so a listener sends
no InitAck to such a peer, and a size past the offer and a refused patch still leave by the one place
that judges the patch first. The tests that hold it are those of the fix
(`refused_init` in `crates/wz-session-core/src/drive.rs` and its callers).

The estimate is a reckoning from the table above, not a reading.
