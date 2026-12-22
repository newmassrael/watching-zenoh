# A handshake's extension chain read where it lies

Replacement `NH-ext-chain`: a structural replacement, the cell `heap` (section 4.8 of
`docs/c-abi-no-heap-pools.md`). Nothing here was built or measured when it was written: a byte
figure is an estimate read off the code, and the coordinator measures each step.

## 1. The cell

A session whose build negotiates any of seven handshake extensions (`transport-lowlatency`,
`transport-qos`, which `open-plan` turns on, `session-extqos`, `session-extcompression`,
`session-extshm`, `session-extauth`, `transport-multilink`) copies every Init's and every
Open's extension chain onto the heap before it judges the message:
`crates/wz-session-core/src/drive.rs:242` (`let owned_chain = chain.held();`) and :265
(`let held: &[ExtEntryOwned] = &owned_chain;`). On a chain read where it lies (`ReadChain`,
the cooperative engine's receive) `ReadChain::held` (`crates/wz-session-core/src/inbound.rs:851`)
collects a `Vec<ExtEntryOwned>`, each entry made owned by `ext_chain::received_entry`, a ZBuf
body copied with it. So every face a listener takes after the open allocates, once per handshake
message, and the two tests that hold a face's accept to no allocation under `c-library-form`
(`tests::listener_heap::a_face_accepted_after_the_open_takes_nothing_of_the_heap`,
`tests::listener_heap::a_udp_face_accepted_after_the_open_takes_nothing_of_the_heap`) count one
block more for each face in those builds. The classification forbids it: section 4.8 names the
extension chains as `Vec` and says this kind "goes to zero by the in-place forms, not by a pool".

zenoh-pico holds no chain: it decodes one extension at a time into a value on the stack and
hands it to the message's callback, then clears it
(`vendor/zenoh-pico/src/protocol/codec/ext.c` @ `_z_msg_ext_decode_iter`, the callback
`vendor/zenoh-pico/src/protocol/codec/transport.c` @ `_z_init_decode_ext`).

## 2. The readers

Each takes `&[ExtEntryOwned]` today. Each becomes a reader of the entries a chain yields
(`impl IntoIterator<Item = E>`, `E: ExtEntryView`, or `ExtEntryBytes<'c>` where it hands
bytes of an entry back), as `ExtChainRead::patch_and_region`, `remote_bound` and
`extkeytable::peer_digest_in` already are, and the judgement hands each `chain.entries()`
(the chain is `Copy`). A slice still yields `&ExtEntryOwned`, so the callers that hold an owned
chain (the copying decode's `HeldChain`, the threaded runtime, the tests) pass theirs unchanged.

| # | reader | where | called from `drive.rs` |
|---|--------|-------|------------------------|
| 1 | `unit_ext::chain_has_ext_eid` | `unit_ext.rs:53` | through 2, 3, 7 |
| 2 | `extlowlatency::peer_offered_lowlatency` | `extlowlatency.rs:67` | 570 |
| 3 | `extcompression::peer_offered_compression` | `extcompression.rs:49` | 613 |
| 4 | `extqos_offer::state_from_exts`, `offers_qos` | `extqos_offer.rs:177`, :204 | through 5, 6 |
| 5 | `extqos::peer_offered_qos` | `extqos.rs:120` | 583 |
| 6 | `extqos::peer_qos_ext_state`, `SessionLinkActions::negotiate_qos_link_against_peer` | `extqos.rs:422`, `session_actions.rs:8828` | 599 |
| 7 | `extshm::peer_offered_shm`, `peer_shm_zbuf_body` | `extshm.rs:171`, :463 | through 8, 9 |
| 8 | `SessionLinkActions::shm_peer_offered` | `session_actions.rs:9537` | 623 |
| 9 | `ShmAuthDispatch::recv_init_syn`, `recv_init_ack`, `recv_open_syn`, `recv_open_ack` and their `shm_recv_*` doors | `extshm.rs:1692`, :1730, :1827, :1918; `session_actions.rs:9655`, :9688 | 641, 643, 661, 663 |
| 10 | `extauth::decode_auth_ext` | `extauth.rs:67` | through 11 |
| 11 | `AuthDispatch::demux`, `recv_stage`, `find_method_sub_ext` and the four `*_recv_*` stages | `auth_dispatch.rs:441`, :469, :567, :487-523 | 687, 691, 703, 709 |
| 12 | `extmultilink::decode_multilink_ext`, `MultilinkDispatch::recv_stage`, `recv_stage_first` and the four `*_recv_*` stages | `extmultilink.rs:340`, :219, :242, :266-303 | 734, 740, 746, 752 |

Twenty-one call sites in `drive.rs` (570 to 752) and the readers above them.

## 3. The bodies it deletes

- `ExtChainRead::held` and its associated type `ExtChainRead::Held` (`inbound.rs:713`, :723).
- `ReadChain::held` and `ReadChain`'s `type Held = Vec<ExtEntryOwned>` (`inbound.rs:840`,
  :851), and `HeldChain::held` with its `type Held` (`inbound.rs:758`, :765).
- `owned_chain` and `held` in `drive.rs` (:242, :265), with their two copies of the seven
  features' cfg.
- `AuthDispatch::demux`'s `Vec<ExtEntryOwned>` (`auth_dispatch.rs:441`): the method entries
  inside the authentication extension are walked where they lie in its ZBuf body, the first entry
  of a method's id taken as today (`find_method_sub_ext` over the walk). With it
  `ext_chain::decode_ext_chain` (`ext_chain.rs:1325`), whose one product reader it is, goes
  to the tests that read an encoded chain back, or goes where those tests walk it as the product
  does.
- `AuthSubExt::from_body` (`auth_dispatch.rs:117`), over an owned entry's body, becomes the one
  projection of an entry as a reader sees it (`ExtEntryView`).

What stays, named so the step is not judged as leaving an old path beside the new one: the owned
chain of the copying decode (`HeldChain` over `InboundFrame`'s extensions) is the threaded
runtime's message form, not a copy made for a reader, and its readers are the same functions.
`AuthSubExt::Zbuf(Vec<u8>)` is what an authentication method is handed. A build only has it
with a configured method, whose credentials the program already gave it. It is section 4.8's too
and is the last step (A5).

## 4. Steps

Every step keeps the tests green. Each is a behaviour-preserving change of a reader's input.
A1 and A2 are one commit on `nh-ext-1222`: the entries a chain yields carry the chain's lifetime
(`ExtChainRead<'f>`, its `Entry: ExtEntryBytes<'f>`), which the shared memory readers that hand
back the `Shm` body need, so the two steps share the trait's change. A3 and A4 are the next
commit: once the authentication and multilink stages walk the entries, nothing reads the owned
copy, so it goes in the same commit. The method entries are walked by `MethodEntries`
(`auth_dispatch.rs`), which reads the whole body once before a method is handed its entry, so a
body that does not decode still refuses the stage. The test that held the copy's length
(`the_chain_read_in_place_answers_the_readers_as_the_held_chain_does`) loses that line, and
`the_negotiated_extensions_read_in_place_answer_as_the_held_chain_does` (`inbound.rs`) holds
every reader of the table to the same answer over both forms of one Init's chain. A5 is the
commit after: `AuthSubExt<B = Vec<u8>>` keeps the owned bytes a method sends, and a receive
stage is handed `AuthSubExt<&[u8]>`, the bytes where they lie in the peer's message.
`AuthSubExt::as_received` is the one way from what a method sent to what it is handed, for the
tests that drive a method outside a handshake.

- **A1**: readers 1 to 8 and 10 take the entries a chain yields. `drive.rs` hands them
  `chain.entries()`. The owned chain is still made for 9, 11 and 12.
- **A2**: reader 9 (shared memory's four receive stages and their doors).
- **A3**: readers 11 and 12. The authentication extension's method entries are walked in place,
  and `AuthSubExt` is projected from an `ExtEntryView`.
- **A4**: the deletions of section 3: `held`, `Held`, `owned_chain`, `demux`'s `Vec`,
  `decode_ext_chain`'s product use. The two `listener_heap` tests pass in every form that carries
  one of the seven features with `c-library-form`, unchanged.
- **A5**: an authentication method is handed its sub-extension's bytes where they lie
  (`AuthSubExt` borrowed). Its implementations in `wz-auth` (`UsrPwdMethod`, `PubKeyMethod`)
  and the test methods follow. This ends the last per-handshake copy of the chain's bytes.

## 5. Bytes

- The four images (`pico-client-coop-nostd`, `pico-default`, `pico-api-coop-nostd`,
  `pico-ship-dll`) carry none of the seven features. `cargo tree -e features -i wz-session-core`
  of each of their forms names `alloc`, `codec-init-body` and `codec-open-body` and none of the
  seven. `drive.rs` compiles neither `owned_chain` nor a reader of the table there, and
  `ExtChainRead::held` is reached by nothing, so the estimate is 0 B in each, at every step.
- In a form that carries them (`open-plan`, the threaded runtime's), the estimate is -600 to
  +200 B. The collect goes: `ReadChain::held`, the growth and drop of a `Vec<ExtEntryOwned>`,
  and the owned copies `received_entry` makes on this path. Each reader is compiled once more over
  the walk where it was compiled over a slice, and the walk decodes an entry again at each reader.
  A reader that asks several identities asks them in one walk (`ext_view::last_of_each_in`).
- RAM: no static byte moves. The heap block of the chain's entries and their ZBuf copies, taken
  and given back at every Init and Open of every face, is not taken.

## 6. Tests

- Red before A4, green after, unchanged:
  `tests::listener_heap::a_face_accepted_after_the_open_takes_nothing_of_the_heap` and
  `tests::listener_heap::a_udp_face_accepted_after_the_open_takes_nothing_of_the_heap` of
  `wz-capi-coop`, under `c-library-form` with `transport-qos` and `udp-listen`: measured
  red at the note's base (`[1, 1]` and `1`) and green after A4. Under `--all-features` they
  stay red after A4 (`[76, 73]` and `15`, one block fewer per face than the base): every block
  left is the link's and the face's (the receive and send regions, the face's row), none of a
  chain's, which is no part of this replacement.
- The readers' own tests in `wz-session-core` (`extqos_offer`, `extqos`, `extshm`,
  `extauth`, `extmultilink`, `auth_dispatch`, `unit_ext`) keep their slice inputs. Each step
  adds, beside each reader it changes, a test that reads a chain walked where it lies
  (`ReadChain`) and the same chain held, and asserts the same answer.
