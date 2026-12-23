# The all-doors DLL by crate and feature, and its first step, 2026-11-25

How the all-doors Windows DLL's bytes were read function by function without building, what they
showed by crate and by feature, the step that lane committed and the one it left.

## 1. Reading the all-doors DLL without a build

A hosted Platform run's Windows package artifact holds the all-doors DLL's PDB with full debug
information. Its procedures' code sizes, read with `llvm-pdbutil dump --symbols` (each
`S_GPROC32` and `S_LPROC32` once by address), sum to the DLL's .text. The hosted run uploaded the
std package only; the no_std package differs from it in std's own share (about -340 KB)
and holds the same wz code. Linux and Windows text agree within 1.5% for one case
(`pico-client-coop-nostd`: 334,821 against 339,744), so a Linux build of the same features is a
second reading (`nm -S --size-sort -C` of the `capi-nostd` build with the `host-peer-ext` features,
which `wz_config.py --resolve-features pico configs/profiles/host-peer-ext.conf` gives); a door's
net cost is that build less the same build without the door's feature.

## 2. The x64 std all-doors DLL (.text 2,305,544 B, 5,110 procedures)

| crate | bytes |
|---|---:|
| wz_session_core | 520,441 |
| wz_capi_pico | 440,764 |
| wz_app_frame | 407,784 |
| wz_capi_coop | 278,485 |
| core | 157,466 |
| wz_runtime_coop | 103,389 |
| alloc | 92,936 |
| wz_codecs | 68,674 |
| wz_ext_pubsub | 63,673 |
| std (absent in no_std) | 46,168 |
| wz_session_mcu | 32,816 |
| sce_rust_runtime | 25,383 |
| wz_runtime_posix | 22,868 |
| wz_capi_port | 16,022 |
| sha2 | 12,836 |

| feature (modules only it uses, a lower bound) | bytes | largest modules |
|---|---:|---|
| message-payload and instance-key | 245,884 | `proto_parse` 60.6K, `proto_schema` 54.1K, `message_payload` 35.3K, `instance_key` 20.1K, `proto_decode` 18.2K, `proto_lex` 14.3K |
| e2e-sender, receiver, demux, supervision | 114,989 | `e2e_profile` 48.6K, `e2e_frame` 19.8K, `e2e_stream_sender` 12.9K, `stream_supervision` 14.6K |
| advanced | 112,695 | `wz_capi_pico::advanced` 50.9K, `advanced_subscriber` 42.4K |
| replay-cache (with segments) | 104,225 | `segment_profile` 21.4K, `segment_chain` 18.9K, `replay_publisher` 17.6K, `replay_subscriber` 14.4K |
| multicast-transport | 71,041 | `group_drive` 32.8K |
| message-catalog | 65,866 | `message_catalog` 57.0K (`Catalog::from_tree` 18.3K) |
| shared-key-ids | 62,082 | `shared_key_ids` 22.4K and core's sort 39.6K |
| config-document and config-policy | 61,593 | `policy_document` 23.3K, `json5` 16.5K, `config_policy` 13.7K |
| app-transport | 49,465 | `app_link` 18.7K, `app_link_table` 15.5K |
| connectivity | 37,320 | |
| scout | 24,441 | |
| conformance-digest | 13,369 | sha2 |

The causes checked: the JSON5 parser is small (16.5 KB); the largest cause is the toolchain that
reads a .proto at run time (lex, parse, schema link, decode, write) and the payload, instance key
and catalog over it, about 312 KB; the e2e bytes are CRC and profile readers, not cryptography; no
regular-expression engine; formatting 36 KB, of it float conversion about 16 KB that time ranges,
retry periods and json5 use; drop glue 669 bodies, 144 KB (6% of .text); duplicate monomorphised
copies, the largest the key-id sort 25.1K.

## 3. The step committed

`KeyIds::new`'s generic body held a closure that took the caller's iterator type, so the key sort
and the entry sort were compiled once per caller (the C door's and the document reader's, 19,042 B
each on the x64 PDB). `new` became a thin shell that collects, and the checks and both sorts moved
to a non-generic `from_given`: the same checks, order and refusals. Expected about -19 KB on x64.

## 4. The step left: the .proto toolchain (about 312 KB)

Keeping the feature's meaning (a .proto read at run time): `proto_decode::Reader::walk`'s three
copies and `message_payload::Writer::message`'s two as one visitor object (about 11 KB); the
errors built with `format!` inside the large functions as static reasons with a place. A
structural change (the .proto compiled to a descriptor by a build tool, the DLL reading the
descriptor) changes what the doors mean and is the owner's to decide.
