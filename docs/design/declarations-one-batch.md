# Declarations: one batch a call, verdicts written where a row moves

Status: design, 2026-12-17, lane perf-tx; nothing here is built. Steps `decl-D2` and `decl-D1` of
`deploy/size_register.toml`, after the put lane's one send (`docs/design/tx-path-one-body.md`,
T1). Marks: **L** read from the run of section 1, **R** read from the code, **E** an estimate.

## 1. The reading

`opcount` of `86a0b5511a` (2026-12-17, package profile `host-peer-ext-admin`, tcp, one host held
alone), instructions an operation net of the paced loop (**L**):

| op | W | P | W/P |
|---|---:|---:|---:|
| declare-pub | 13,401 | 11,275 | 1.19 |
| declare-qbl | 17,030 | 13,850 | 1.23 |
| declare-sub | 16,425 | 14,261 | 1.15 |
| put | 2,283 | 2,375 | 0.96 |

A `declare-sub` operation sends four network messages on both sides (the key's declaration, the
subscriber's, its undeclaration and the key's). Read inclusive over the 12,000-operation run (**L**):

- wz's send of one declaration, `dispatch_network_message_in`, about 1,711 a message, of which
  its encode (`LentDeclaration::lay`) 362; zenoh-pico's `_z_send_n_msg` about 1,525, of which
  its encode (`_z_network_message_encode`) 554. The encode is wz's win. What loses is the send
  around it, about +380 a message, paid by every declaration because each leaves as a batch of its
  own: `dispatch_network_message_in` itself 176, `push_within` 204, `StreamFlow::hand_over` 106,
  `TxRoute::write` 92, `room_for` 84, `send_batch` 64, `offer_lent` 58, `batch_from` 54 (self).
- `Declarations::publish_verdicts_at` (`crates/wz-capi-coop/src/engine.rs`) about 1,160 a
  `declare-pub` operation inclusive (553 self), 246 self a `declare-sub` one: every hold that
  declares moves the tables' declared epoch, so its let-go judges every kept write filter row
  again and forgets every prepared put, whatever the declaration was.

## 2. D2: a write filter's verdict is written where its row moves

What a filter's verdict reads (**R**): the faces' links, the declarations its peers made that meet
its key, the session's own subscribers where they are delivered to, the groups it does not ask.
Each of those changes in one place of the tables. The verdict of a row is written there, for the
rows the change meets, and nowhere else: the declaration or undeclaration of a write filter judges
its own row; a peer's declaration or retraction judges the rows whose key it meets; a local
subscriber judges the rows that deliver to own subscribers; a link that comes up or goes, and a
group asked or left, judge every row, as now. A prepared put is forgotten with its row's verdict,
not with every row's.

Deleted: the walk of `kept_write_filter_rows` in `publish_verdicts_at` at every let-go, the
`VerdictInputs` comparison that decides it, and `PreparedPuts::forget_all` (each row's is
forgotten with its verdict). Red test first: a session with no write filter declares and
undeclares a subscriber with no verdict written (red while the let-go walks the rows); a
declaration of a peer that meets one filter's key writes that filter's verdict alone.

Expected (**E**): about -1,000 a `declare-pub`, -250 a `declare-sub` or `declare-qbl`.

## 3. D1: the declarations of one call leave in one batch

A declaration call's hold writes its messages (the key's and the entity's, or the entity's
retraction and the key's) into the Control conduit's open frame and the frame leaves once, as the
hold lets go, where now each message opens, writes and hands over a batch of its own. The order
of the barrier with the data conduits stays as it is: the frame leaves before any data staged
after the call.

Deleted: the per-message close of a Control frame in the declaration's send (the express flush
of each told change, `replay::send_change` through `dispatch_asked`), so the room, the offer and
the hand-over are paid once a call. Red test first: a subscriber's declaration on a key not yet
declared is one write of the link's socket (two now).

Expected (**E**): about -450 a declaration call, -900 a `declare-sub` operation.

## 4. What this note does not claim

No figure here is of a tree with either step; both estimates wait on `opcount` of each step's tip
against the tip before it, and a step that lowers neither its op nor the images is reverted.
