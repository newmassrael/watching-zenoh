# Windows lane (arch-win-ext): the DLL's growth, its link, and the extension doors

The Windows rows of `deploy/pico_host_ceiling.json` grade the read-only sections of the DLL (its
code, constants, unwind data and export table, `pico_windows_package.py` `pe_sizes`) against
zenoh-pico built in the same job. This note reads why those rows rose from the hosted reading of
2026-11-25 to that of 2026-11-27, what the link and code generation of the DLL still lack, and what
each extension door costs, and it states the steps that remove bytes, each landable alone. It
extends `docs/c-abi-architecture.md` (principles P1 to P12, layers L0 to L4, migration section 5),
`docs/c-abi-size-diet.md` and `docs/size/win-budget/size.md`; it changes none of them.

## 1. What of the migration has landed (read from `git log origin/main`)

| step of section 5 | state on main | what it means for the Windows DLL |
|---|---|---|
| 1 ledger gate | landed (`scripts/lib/size_ledger_gate.py`, `deploy/size_ledger.json`) | Linux only: the ledger reads ELF line tables; the Windows rows grade section sizes, no area |
| 2 totality lints | landed with a register (`scripts/lib/totality_debt_gate.py`) | same code on both hosts |
| 3 transport views | landed | same |
| 4 one table set | partly: the slot maps and the session's one table set (`session_tables.rs`, 2026-11-23), the region's lent tables (`bounded.rs` `TableLender`, `wz-capi-coop/src/arena.rs`, 2026-11-25); the engine's registry still holds its own tables | lane arch-l3-rows |
| 5 thin facade | not landed: `wz-capi-port` is still in the release graph (`cargo tree -p wz-capi-pico-lib` for the host-peer features) | lane arch-l4-facade |
| 6 thin driver | 6a partly (a session's region reserved with its arena, 2026-11-25); 6b to 6d open | lane arch-l0-driver |
| 7 SCE codegen totality | open | SCE |

## 2. The growth of 2026-11-25 to 2026-11-27, attributed

### 2.1 The readings

`pico-api-windows-x64` (the release profile without wz's doors, `LIKE_PROFILE = "host-peer"`, as it
was until D-API-1 of `api-size.md` section 4.1 made it the preset with the release's four switches), from
the job log of each completed Platform run between the two rows (`gh api
repos/{owner}/{repo}/actions/jobs/<job>/logs`, the lines `pico-api-windows-x64: text=`), with the
size gate's client on the same host:

| run | head | api x64 text | step | .text | .rdata | .pdata | client x64 text |
|---|---|---:|---:|---:|---:|---:|---:|
| 45556149010 | 20ee0c0a19 | 1,072,858 | | 949,848 | 100,666 | 22,344 | 309,972 |
| 45627233202 | 4f8c806a44 | 1,088,582 | +15,724 | 968,184 | 98,162 | 22,236 | 302,062 |
| 45654176033 | 65283e4307 | 1,092,586 | +4,004 | 972,888 | 97,522 | 22,176 | 302,378 |
| 45694985181 | a5c0c53c0b | 1,091,918 | -668 | | | | 302,098 |
| 45710597332 | cf6ca09636 | 1,093,518 | +1,600 | 973,816 | 97,538 | 22,164 | 302,370 |
| 45751782241 | b405504697 | 1,095,092 | +1,574 | 989,624 | 88,320 | 17,148 | 290,550 |
| 45798145732 | 72ce26dae9 | 1,095,108 | +16 | | | | 290,566 |
| 45855288322 | 9d2add546c | 1,078,344 | -16,764 | 974,904 | 86,256 | 17,184 | 285,646 |
| 45886271611 | 6879b6e18d | 1,098,061 | +19,717 | 995,009 | 85,304 | 17,748 | 287,929 |
| 45891778676 | f5a045229a | 1,097,725 | -336 | | | | 288,113 |
| 45903071476 | e96298f265 | 1,096,169 | -1,556 | | | | 287,513 |
| 45923879841 | 9136bec74d | 1,092,305 | -3,864 | 989,137 | 85,420 | 17,748 | 284,077 |

The x86 rows moved the same way (api x86 993,151 to 1,005,604, +12,453). The reference moved too:
zenoh-pico x64 409,384 to 408,138 and x86 317,739 to 317,011, since its DLL is linked by the same
`lld-link` as wz's (`1f209f47c7`, `fix(package): Link the Windows size reference with the DLL's
linker`). Of the x64 ratio's rise from 2.6207 to 2.6763, 0.0081 is that denominator and the rest is
wz's +19,447 bytes.

### 2.2 The intervals and what landed in them

| interval | x64 | what landed (first-parent landings; commits that touch `crates/*/src`) |
|---|---:|---|
| 20ee0c0a19..4f8c806a44 | +15,724 | the int-fix and int191 to int195 integrations (395 source commits): the fixed session's state in its region (`feat(capi-coop): Keep a fixed session's ... in its region`), the one-link and direct reads (`sz-direct`, `struct-*`), handing samples, queries and replies one row at a time from the read, the SCE pin `b616325c65` with its regenerated codecs |
| 4f8c806a44..cf6ca09636 | +4,936 | the int196 to int204 integrations (116 source commits): the clocks' and the sleep's one body, the lease and handshake bounds counted from the end of a millisecond, the size ledger's line-table ruler |
| cf6ca09636..b405504697 | +1,574 | the C library crate and the host engine: `058afaed50` (`Split the C library artifact from the ABI rlib`), `e5ccf14226` (`Name os-host as the pico base's engine feature`), `451e94b75c` (`Build the Windows pico DLL as the C library crate`): .text +15,808, .rdata -9,218, .pdata -5,016 (418 fewer unwound functions) |
| d3ce0c261b..9d2add546c | -16,764 | int206 and `b41ebe855e` (`Compile the cookie MAC's SHA-256 small on a host`): `sha2::sha256::compress256` 11,594 to 693 bytes in the release DLL; the table walks by stride (`c0f4cb0ffd`, `3cc981fc43`) |
| 9d2add546c..6879b6e18d | +19,717 | the direct read of every face (`23c219abbd` `Hold every face's send place for an operation`, `edfad95157` `Send a direct publish to each face on its own hold`, `284bcb7501` `Read every direct face after one wait`), whose operation body is the 22 copies of 2.3; the C runtime in the library (`1efd7e1f01`, `f5e2976475`: `wz-msvc-runtime` +5,025 bytes of functions, Visual Studio's startup bodies about -2,900), the group read of the multicast lane (`88710f3c2f` to `ba5926333f`: `group_drive::step_reading` 13,938, `HeldSession::build` 7,521 and `GroupPump::step` 6,180 new, `group_drive::step` 9,080 and `GroupTxStage::held_to` 4,786 gone), `df0fbc3340` (`Read a quiet face alone to its look's deadline`) |
| 6879b6e18d..9136bec74d | -5,756 | `43277507df`, `41a6aa071a` (one body for the endpoint texts and the lazy sample views), `e849cc60a6`, `997327ce1e` |

### 2.3 The release DLL by owner, function by function

No hosted run uploads the like-for-like DLL; the release DLL (host-peer and every door) is uploaded
with its PDB (`pico-windows-package-x64-single[-nostd]`). Its function bytes (each body once, by its
address, from `llvm-pdbutil dump --symbols`), run 45556149010 against run 45923879841: 3,705 bodies
of 1,428,408 bytes against 3,020 of 1,520,749; the read-only sections 1,649,918 against 1,703,725.

| owner (first path segment) | 11-25 | 11-27 | change |
|---|---:|---:|---:|
| wz_capi_coop | 198,742 | 302,552 | +103,810 |
| wz_capi_pico | 242,668 | 325,208 | +82,540 |
| wz_session_core | 352,199 | 312,724 | -39,475 |
| wz_session_mcu | 31,422 | 49,554 | +18,132 |
| core | 108,211 | 92,588 | -15,623 |
| wz_app_frame | 152,497 | 139,039 | -13,458 |
| sha2 | 12,836 | 693 | -12,143 |
| wz_app_schema | 59,320 | 47,389 | -11,931 |
| wz_codecs | 45,302 | 34,654 | -10,648 |
| wz_runtime_posix | 21,790 | 13,481 | -8,309 |
| sce_rust_runtime | 16,763 | 9,153 | -7,610 |
| wz_runtime_coop | 70,354 | 77,586 | +7,232 |
| wz_msvc_runtime | 0 | 5,025 | +5,025 |

685 fewer bodies with 92 KB more code: the engine's and the doors' bodies took in what the session
core, the codecs and `core` held as bodies of their own (fat LTO inlines across the crates), and two
generic bodies of the direct read multiplied: `wz_capi_coop::engine::direct::...::run` in 22 copies
(24,999 bytes, none on 11-25) and `wz_session_core::tx_buf::...::write_wire` in 20 (11,273).

### 2.4 Why the Linux case read the other way

1. The case differs. Layer C1cs's `pico-client-coop-nostd` is `os-host,link-udp`; the Windows
   like-for-like is host-peer: `scout, peer, multicast-transport, query, queryable, liveliness,
   liveliness-get, advanced, unstable-api, connectivity, multi-thread`. The groups' read, the peers'
   direct read and the query legs of those landings are in the second alone. The same window moved
   the Windows client the way it moved Linux: 309,972 to 284,077.
2. The ruler differs. The Linux ledger counts function bytes; the Windows row counts every read-only
   section, so each body adds its `.pdata` entry (12 bytes), its `.xdata` record and, on
   average, 7 bytes of `int3` before the next 16-byte boundary: a generic copy costs about 30 bytes
   more on Windows than in the ledger.
3. The denominator moved (2.1), and the C runtime is now the library's (2.2).

### 2.5 Commands for a symbol diff

From the hosted artifacts (any Linux host with `gh` and `llvm-pdbutil`; the release DLL and its PDB):

```sh
gh run download 45556149010 -n pico-windows-package-x64-single-nostd -D old
gh run download 45923879841 -n pico-windows-package-x64-single -D new
for s in old new; do
  (cd "$s" && unzip -q -o ./*.zip)
  llvm-pdbutil dump --symbols "$s"/*/release/bin/wz_capi_pico.pdb |
    awk -v q='`' '/S_[GL]PROC32/ { n = $0; sub("^[^" q "]*" q, "", n); sub(q "$", "", n); getline;
           if (match($0, /addr = [0-9a-f]+:[0-9a-f]+, code size = [0-9]+/)) {
             split(substr($0, RSTART, RLENGTH), a, /[ ,=]+/); print a[2] "\t" a[5] "\t" n } }' |
    sort -u -t "$(printf '\t')" -k1,1 > "$s.fns"
  awk -F '\t' '{ c = $3; sub(/^enum2\$</, "", c); sub(/[:<].*/, "", c); b[c] += $2 }
       END { for (k in b) print k "\t" b[k] }' "$s.fns" | sort -t "$(printf '\t')" -k1,1 > "$s.owners"
done
join -t "$(printf '\t')" -a1 -a2 -e 0 -o 0,1.2,2.2 old.owners new.owners |
  awk -F '\t' '{ print $3 - $2 "\t" $0 }' | sort -n
```

The like-for-like DLL of a commit, on pc3-win, from `crates/` (the line the `--size-features` step
runs, with its debug information on so the PDB names every body):

```sh
CARGO_PROFILE_CAPI_NOSTD_DEBUG=full cargo rustc -p wz-capi-pico-lib --lib \
  --target x86_64-pc-windows-msvc --no-default-features \
  --features abi/os-host,abi/link-udp,abi/scout,abi/peer,abi/multicast-transport,abi/query,abi/queryable,abi/liveliness,abi/liveliness-get,abi/advanced,abi/unstable-api,abi/connectivity,abi/multi-thread \
  --profile capi-nostd --config .cargo/capi-nostd.toml --target-dir target/api-x64 \
  -- -C link-arg=/Brepro -C link-arg=/PDBALTPATH:%_PDB%
llvm-pdbutil dump --symbols target/api-x64/x86_64-pc-windows-msvc/capi-nostd/deps/wz_capi_pico.pdb
```

A door's row is the same line with `,abi/<door>` appended to the features.

## 3. The link and the code generation of the DLL

What the linker was given is in the PDB (`S_ENVBLOCK` of the linker's module, run 45923879841):
`/OPT:REF,ICF /DLL /DEBUG /Brepro /NODEFAULTLIB`, linked by `rust-lld` as `lld-link`.

| setting | Linux (`capi-nostd`) | Windows | state |
|---|---|---|---|
| one program, one codegen unit | `lto = "fat"`, `codegen-units = 1` | same profile | held |
| speed of the per-sample code | `opt-level = 3`; the code run once (`wz-app-schema`, `wz-auth`, `wz-tls-pem`, `sha2`) at `"s"` | same profile | held |
| panic | `abort` | same | held |
| unused code and data removed, identical bodies folded | rustc's `--gc-sections`; identical bodies made aliases of one address (the ledger counts them once) | `/OPT:REF,ICF`, given by rustc (read from the PDB above) | held |
| debug information | line tables, measured with it taken off | full, in the PDB beside the DLL; no byte of it is in a graded section | held |
| unwind tables | dropped (`force-unwind-tables=no`, T7) | kept: x64 exception dispatch reads `.pdata`; the reference keeps its own | held (both sides) |
| relative relocations | packed (T6) | `.reloc` is discardable and not graded | not applicable |
| section and file alignment | not graded | the rows read each section's size in memory, not its aligned extent | not applicable |
| jump tables | LLVM's floor (the floor of 8 was taken back, `74968fff53`) | same | held |
| alignment of innermost loops | 16 bytes, padded with no-ops | 16 bytes; 18,867 bytes of no-ops of two bytes or more in the x64 release DLL (`llvm-objdump -d`, 2,399 of them) | **missing: step W1** |
| alignment of functions | 16 bytes, between bodies; not in the ledger, in the section | 16 bytes, 21,860 bytes of `int3` in the x64 release DLL | **missing: step W2** |

The 554 one-byte no-ops are the x64 rule that a call must not end in an epilogue; they stay.

## 4. The extension doors

### 4.1 What each door adds

Each row is host-peer with one door, against host-peer (`--size-features`, "adds +N bytes"):

| door | implies | x64 11-25 | x64 11-27 | x86 11-27 | x64 beyond what it implies |
|---|---|---:|---:|---:|---:|
| message-payload | message-catalog | 250,948 | 250,944 | 220,624 | 121,020 |
| replay-cache | query, queryable, remote-declaration-watch, e2e-receiver | 168,052 | 169,576 | 154,084 | about 76,000 |
| message-catalog | | 124,636 | 129,924 | 111,020 | 129,924 |
| instance-key | | 111,508 | 110,032 | 96,164 | 110,032 |
| e2e-sender | | 76,092 | 83,024 | 70,668 | 83,024 |
| e2e-sender-demux | e2e-receiver | 74,136 | 80,900 | 70,524 | 2,520 |
| e2e-receiver | | 73,468 | 78,380 | 67,776 | 78,380 |
| app-transport | | 61,852 | 67,880 | 65,860 | 67,880 |
| config-document | config-policy | 54,384 | 49,968 | 45,188 | 26,376 |
| device-requires | | 40,312 | 40,036 | 27,976 | 40,036 |
| shared-key-ids | | 23,436 | 26,664 | 24,088 | 26,664 |
| config-policy | | 28,696 | 23,592 | 24,492 | 23,592 |
| time-base | | (no row) | 21,244 | 20,848 | 21,244 |
| remote-declaration-watch | | 16,792 | 15,220 | 14,340 | 15,220 |
| e2e-supervision | | 9,444 | 13,892 | 13,288 | 13,892 |
| conformance-digest | | 176 | 128 | 124 | 128 |

The doors over `wz-app-frame` (e2e-sender, e2e-receiver, instance-key, message-catalog,
message-payload, replay-cache) each pay for the frame crate's common part again in their own row,
since each row is host-peer with that door alone. Of that crate's reach in the release DLL, the
largest parts that no sample's own work runs are its JSON reader of profiles (`wz_app_schema::e2e_profile`, 23,609 bytes, `Profile::from_tree` 8,498
of them), `alloc`'s ordered map (`alloc::collections`, 22,603 in the release DLL) and the
formatting machinery of refusals written as text (`core::fmt`, 9,393).

### 4.2 The layers that hold one fact twice, in these doors

| fact | held by | and again by |
|---|---|---|
| the reader of a payload's schema, run once when a schema is handed over | `wz-app-schema` (the `.proto` text reader), built for size | closed (D1): the compiled descriptor's reader was `wz-app-frame`'s (39,635 bytes), built at `opt-level = 3`, and is `wz-app-schema`'s `proto_descriptor` |
| the catalog's document, read once | `wz_app_schema::catalog_plan::CatalogPlan` (built for size) | `wz_app_frame::message_catalog::Catalog::parse`, at level 3, inlined into the door: `zext_message_catalog_new` is 15,951 bytes |
| each catalog message's key expression | `Catalog`'s `key_expr: String` | the door's `Held::keys: Vec<CString>` (`wz-capi-pico/src/message_catalog.rs`), a second copy made for C |
| a refusal | the reader's typed cause | the same cause written to a `String` with `format!` and handed to the door (`write_refusal(refusal, &why.to_string())`) |
| a replay publisher's ring and a subscriber's round | `wz-session-core` (`replay-cache`) | the door's `replay_publisher::Shared` and `replay_subscriber::State`, with `on_query` (5,787) and `on_reply_drop` (2,855) bodies of their own |
| the host's entropy | `wz_runtime_posix::windows::WindowsEntropy` (`ProcessPrng`) | none in the cooperative library: `random_fill` (`wz-capi-pico/src/os/windows.rs`) calls the same `ProcessPrng`; the `getrandom` crate stays in the graph (the SCE runtime's session id with `std`, `scout.rs` under the tokio engine) and is called by neither, so the import libraries the build script writes for `bcrypt` and `advapi32` serve the link alone and the DLL imports no `bcrypt.dll` (`win-perf.md` R3) |

### 4.3 The largest three

- **message-payload** (121,020 bytes beyond the catalog). The schema reader of `FileDescriptorSet`
  is cold code built for speed; `Payload` and `Writer` (`wz_app_frame::message_payload`, 24,344) and
  the door's `set_at` (9,013) are the per-sample part. Design: the descriptor reader moves to
  `wz-app-schema` beside the text reader, both yielding the same `proto_types` tables, so the crate
  boundary is again the line between once and per sample (step D1); the door sets and reads values
  through one body per kind of value, a typed path resolved once into a field index the program
  keeps (step D4).
- **replay-cache** (about 76,000 bytes beyond what it implies). The door holds the replay state the
  session core already has a row for. Design: the publisher's ring and the subscriber's round are
  session-core rows reached by handle (P1, P7); the door answers a query and orders a reply by one
  call into the core; `PieceJoiner::join` (11,491) joins pieces in the place the round lends rather
  than into a `Vec` (step D5).
- **message-catalog** (129,924). Read once, yet its parse is level-3 code inlined into the door, its
  keys are kept twice and its refusals drag `core::fmt` and `alloc`'s ordered map in. Design: the
  catalog is `wz-app-schema`'s value, read once into tables sized by the limits the runtime lends
  (`limits_lent`), each key stored once with its terminating NUL so the door lends a
  pointer into it (step D2); a refusal is a typed cause with the document path as offsets, written
  as text only by the door that hands it to C, through one writer (step D3).

## 5. Steps

Each lands alone; the bytes are estimates from the readings above unless marked measured.

| step | change | bytes (estimate) | receive Ir (about 3,073 per message) | held by |
|---|---|---|---|---|
| **W1 (landed here)** | no innermost loop aligned on x86 and x64 (`-x86-experimental-pref-innermost-loop-alignment=0`, `crates/.cargo/capi-nostd.toml`) | pico-client-coop-nostd ledger -1.3 to -2.7 KB (1.2% of text is loop padding); api x64 -6 to -12 KB; release x64 up to -18.9 KB | no-ops removed from loop entries: equal or lower, never higher; no call added | the cost gate's selftest (`config_rustflags` of the file per target, and the flag in the built case's flags); the ledger and the Windows rows read the bytes; the perf matrix reads Ir and cycles |
| W2 | functions at 2-byte boundaries (`-align-all-functions=1`) on x86 and x64 | api x64 -8 to -12 KB; release x64 about -19 KB; nothing in the ledger, which counts no padding | none: padding between bodies is never executed; cycles read on pc3-win and the Linux matrix before it lands | as W1 |
| D1 (done) | the `FileDescriptorSet` reader into `wz-app-schema`, reading the bytes in place: no schema of `descriptor.proto` built and no listing of the set made | the reader with the nanopb options 42,225 (x64 release), to under 20,000 | none (run once per schema); the wire's steps, which a payload's reader shares, inline in each crate | `wz-app-frame`'s `proto_descriptor_tests`, which hold its walk of the bytes to the typed reader's; the payload doors' tests |
| D2 | the catalog read by `wz-app-schema` into fixed tables, keys stored once | message-catalog -15 to -25 KB, every door implying it the same | none | `message_catalog_tests`; `wz-capi-pico`'s catalog door tests |
| D3 | refusals as typed causes, one text writer at the door | -6 to -10 KB in each `wz-app-frame` door that is the build's only user of `core::fmt` | none | the refusal tests of each reader, by cause and path |
| D4 | the payload's value doors through one body per kind, the path resolved once | message-payload -10 to -20 KB | per value set or read: lower (no path walk) | `message_payload_tests`, the door tests |
| D5 | replay state in the session core's rows; joins in the lent place | replay-cache -20 to -35 KB | none on a plain sample; a replayed one lower (no copy) | the replay round tests of the core and the door |
| D6 (done) | the bodies that join the pieces of a message in an image through one, `wz-app-schema`'s `piece_runs`: the runs of bytes that arrived, and a piece put where it stands. The transfer endpoint and the replay joiner use it, the joiner keeping what is its own (the live and the replayed streams, and the bound on what they hold). Not on it: `transfer_reassembly::Reassembler`, which promises to join whatever the order and the gaps, from a bit for each segment in storage whose size is in its C door, where runs are a bounded number of gaps; and `segment_chain`'s ledger, which tells a capture's reader of each piece and which no C ABI's library links now | the bodies 9.7 KB (release x64), to 4 KB at most beside the reassembler's 1,929 | per piece: equal or lower (`message_ir`'s `join` and `pieces_received`) | `piece_runs::tests`, `replay_pieces::tests`, `transfer_endpoint::tests`, and `message_ir` |
| D7 (done) | the node of a transfer protocol into `wz-app-schema`: what runs a few times for each message built for size, what every piece runs `#[inline]` and so built where it is called, and no call from the one into the other while a piece is neither the first nor the last | the node and its messages 34,148 (x64 release), to under 22,000 | per piece: equal or lower (`message_ir`'s `pieces_sent`, `pieces_received` and `transfer`) | the node's own tests (`transfer_endpoint::tests`), and `message_ir` |
| D8 (done) | the reader of a transfer protocol's description takes each member through one body of its key and kind (`json_doc::Members`), in place of the steps written out at each member; a record's and a protobuf message's fields are one loop, and so are `when` and `roles` | the reader 21,725 (x64 release), to 13,000 | none (run once) | `transfer_protocol_tests`, every refusal by its place |
| D9 (done) | the C doors of the transfer node: each call of the node that no piece makes is one body built for size, as are the protocol and the slots it borrows (`transfer_endpoint::Parts`), and every door takes the locked state by one call | the doors 19,270 (x64 release), to 14,000 | none on a piece's way | `wz-capi-pico`'s `transfer_endpoint` tests |
| E1 | one entropy body on Windows (`WindowsEntropy`) for wz's own callers | under 1 KB; the doors stop naming `getrandom` (the SCE runtime's remains an SCE item) | none | the scout and session id tests on Windows |

The generic copies of the direct read (`engine::direct::...::run` x22, `tx_buf::...::write_wire` x20)
are the engine's and the session core's send side, lane arch-engine-own; each copy costs the Windows
rows about 30 bytes beyond its body (2.4).

## 6. Verification of W1 (the main session's)

- Layer C1cs: `pico-client-coop-nostd`'s ledger total and every area at or under their rows; its
  multi-byte no-ops counted before and after (`objdump -d --no-show-raw-insn <lib> | grep -c
  'nop[wl]'`).
- The cost gate's selftest (`capability_cost_gate.py --selftest`).
- The perf matrix's arm W, receive Ir per message against the last reading (about 3,073): equal or
  lower.
- Platform's Windows package job: `pico-api-windows-*` and `pico-release-windows-*` read lower.

## 7. The eight doors with no design: readings, budgets and steps

The owner's ruling of 2026-11-28: the single-door rows (`pico-api-windows-WIDTH-with-DOOR`) and the
release rows are not cells to win against zenoh-pico, which has no counterpart of any of these doors;
each door has a size budget of its own, at x64 and at x86, proposed here with its reasons, approved
by the owner and then held by a gate row. The win target stays the zenoh-pico preset's bundle
(`pico-api-windows-WIDTH`, `pico-api-coop-nostd`, the client and peer cases). This section reads
the eight doors 4.2 and 4.3 did not (app-transport, config-document, config-policy, device-requires,
e2e-supervision, remote-declaration-watch, shared-key-ids, time-base), proposes each budget and
states the steps that bring each door within it.

### 7.1 The readings

Platform run 46074485298 (head `ab79e5a6a8`, 2026-11-28), the Windows package jobs'
`--size-features` lines: what each door adds to `pico-api-windows-WIDTH` (x64 973,125, x86
907,051 against zenoh-pico's 408,138 and 317,011), by section. x86 has no `.pdata`.

| door | x64 adds | .text | .rdata | .pdata | x86 adds | .text | .rdata | row ratio x64 / x86 |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| app-transport | 69,972 | 64,032 | 4,248 | 1,692 | 66,220 | 64,000 | 2,220 | 2.5557 / 3.0701 |
| config-document (implies config-policy) | 55,320 | 45,248 | 9,676 | 396 | 48,652 | 43,088 | 5,564 | 2.5198 / 3.0147 |
| device-requires | 44,000 | 41,936 | 1,452 | 612 | 30,305 | 29,328 | 977 | 2.4921 / 2.9569 |
| shared-key-ids | 27,720 | 26,928 | 480 | 312 | 24,392 | 24,160 | 232 | 2.4522 / 2.9382 |
| config-policy | 24,600 | 16,288 | 8,228 | 84 | 24,012 | 19,120 | 4,892 | 2.4446 / 2.9370 |
| time-base | 21,740 | 21,104 | 384 | 252 | 21,504 | 21,184 | 320 | 2.4376 / 2.9291 |
| remote-declaration-watch | 14,956 | 14,704 | 132 | 120 | 14,068 | 14,000 | 68 | 2.4209 / 2.9056 |
| e2e-supervision | 13,624 | 11,776 | 1,584 | 264 | 12,840 | 11,520 | 1,320 | 2.4177 / 2.9018 |

No hosted run uploads a single-door DLL, so the bodies are read in the release DLL of the same run
(`pico-windows-package-WIDTH-single`, every door, its PDB): each body once by its address, placed by
its path with the generic arguments left out (2.5's command). A body that only a door's module names
is the door's; what the row adds beyond those bodies ("rest") is code of other layers the door
widens or calls a second time, and the `.pdata` and `.xdata` of every body. In the release DLL a
body may be shared with another door (noted where it is), so "named" is an upper bound for the
door's own modules and "rest" a lower bound for what lies elsewhere.

| door | named x64 | by layer (x64) | rest x64 | named x86 | rest x86 |
|---|---:|---|---:|---:|---:|
| app-transport | 42,496 | L4 `wz_capi_pico::app_transport` 2,087; L2 link table and the program's port (`wz_session_core::app_link_table`, `app_transport`) 22,419; L0 the links over it (`wz_runtime_coop::app_link`, `either_links`) 17,990 | 27,476 | 44,568 | 21,652 |
| config-document | 32,438 | L4 `config_policy::{zext_config_apply_document, DocumentRows, next_member, zext_runtime_limits_apply_document}` 15,631; L3 `json5_lex` and `json5` and the document's composition 16,807, of which the tree parser (`json5::Parser`, `parse`, `decode`, 5,095) is read by the catalog doors and is probably not in this row | 22,882 beyond config-policy's | 24,650 | 24,002 beyond |
| device-requires | 17,472 | L4 `device_requires` 2,558; L3 `wz_session_core::facilities` 14,914 (`device_requires_of` 10,959) | 26,528 | 11,418 | 18,887 |
| shared-key-ids | 15,094 | L4 `key_ids` 1,275; L3 `shared_key_ids` 13,819, of which `read_member_in` and `next_member_in` (5,569, the document's member) are config-document's too | 12,626 | 12,208 | 12,184 |
| config-policy | 8,494 | L4 `config_policy` (the policy and profile doors) 2,734; L3 `policy_document`, `policy_binding` 5,760 | 16,106 | 8,019 | 15,993 |
| time-base | 7,358 | L4 `time_base` 4,726; `wz_node_time::time_base` and the port's 2,632 | 14,382 | 7,421 | 14,083 |
| remote-declaration-watch | 5,932 | L4 `decl_watch` 4,685; L3 the engine's `decl_watch` 1,247 | 9,024 | 6,155 | 7,913 |
| e2e-supervision | 8,193 | L4 `stream_supervision` 8,193, the supervisor (`wz_session_core::stream_supervisor`) inlined into it | 5,431 | 8,031 | 4,809 |

Where the rest lies, read from the source of each door (what its feature switches on in the layers
below the door) and to be confirmed body by body by M0 (7.4):

- **app-transport.** `PicoLinks` becomes `EitherLinks<HostLinks, AppLinks>`
  (`wz-capi-pico/src/session.rs`), so every engine body generic over the links carries a second arm
  for each call into them; the engine is built once (P5), but each of its calls into its links is a
  match of two stacks.
- **device-requires.** The door reads the config as `z_open` does (`open_config`,
  `resolve_open`, `group_endpoint`, `checked_endpoint`, the engine's endpoint grammar): bodies that
  had one caller, inlined into `z_open`, get a second one. Its answer builds ordered sets of words
  (`BTreeSet<&str>`: `alloc`'s ordered map in a row whose base has no other user of it) and writes
  its JSON with `format!`; a non-IP endpoint is read by the any-locator grammar, whose refusal
  writes the grammar's error by `Debug`. x86 reads 13.7 KB under x64, the largest gap of the eight.
- **shared-key-ids.** The key-wire choice at each send (`key_wire`, `reply_key`, under 15 gates in
  `session_actions.rs` and 32 in `wz-capi-coop/src/engine.rs`) and the receive's second space
  (`MappingSpaces::with_shared`, `wireexpr_resolve.rs`), inlined at their sites.
- **config-policy.** Its `.rdata` is 8,228 bytes on x64 and 4,892 on x86: the generated name tables
  of the policies, their values and the profiles, kept as `&str` pairs whose size is pointer width.
  The rest of its `.text` is the resolution under the open (`resolve_under`, each field's
  `select_*`), inlined into `z_open`.
- **time-base.** `SessionClockOf` becomes the enum `SessionClock { Host, Program(TimeBaseHold) }`
  (`wz-capi-pico/src/time_base.rs`): every holder of the clock (the runtime, its time sources, the
  scout's) clones and drops an `Arc` arm, and each read is a match. The program's read itself is
  called from 13 sites (`TimeBaseHold::now_ns`, counted in the x64 disassembly), about 0.7 KB.
- **remote-declaration-watch.** The dispatch's observers become `WatchObserver` in place of
  `NoSink` (`wz-capi-coop/src/engine/registry.rs`), so the slot observer's dispatch bodies carry the
  telling of each declaration (`drain_declare_replies` in two copies, 1,590 and 1,218); the
  registry's 17 gates and the engine's 18.
- **e2e-supervision.** The door's own task (`zext_stream_supervisor_start_task`, 2,521) and its
  clock; the rest is small.

### 7.2 The budgets proposed (for the owner's approval)

What a door should cost is what its work costs written once, in the layer that owns it: its doors,
its own state and rules, and one call at each seam it hooks, with no second copy of what another
layer holds (P1), no widening of the engine's generic bodies by a type of its own (P5), and no text
machinery (`core::fmt`, an ordered map) its work does not need. The unit costs are read from the
same DLL: a door that checks its arguments and calls one body is 100 to 400 bytes
(`zext_transport_new` 373, `zext_transport_event` 334, `zext_config_key_wire_form_for` 391,
`zext_stream_supervisor_received` 706); a body is about 30 bytes more on Windows than its code (2.4).
x86 is held a little under x64: its code is about as large and it has no `.pdata`.

| door | its work | now x64 / x86 | budget x64 | budget x86 | why this much |
|---|---|---:|---:|---:|---|
| app-transport | 9 doors; a table of the program's links (handles, kind, the app-link machine, bytes handed in and not read, waiters); the link of a stream and of a datagram over it; one more link kind in the stack | 69,972 / 66,220 | 24,000 | 23,000 | doors about 3 KB; the table and the machine about 9 KB (the sans-I/O table is 13 KB of named bodies today, five `with` closures of 0.5 to 1.6 KB among them); the links about 6 KB (18 KB today, half of it waits of their own); the kind's arm in the stack about 1 KB; and a margin of a fifth |
| config-policy | 2 doors (a policy and a profile by name); the names of the policies, their values and the profiles; the layered resolution with each value checked against the build's domain | 24,600 / 24,012 | 12,000 | 11,000 | resolution and checks about 6 KB (one table-driven select, not a body per field); the names about 4 KB as one packed table (they are 8.2 KB on x64 as pointer pairs); doors about 1 KB |
| config-document | beyond config-policy: one JSON5 lexer that reads the `zext` member and skips the rest; the member readers (profile, policies, limits, owned address, transport); 2 doors | 55,320 / 48,652 | 22,000 | 20,000 | config-policy's 12 KB (11 KB on x86) and 10 KB (9 KB) beyond it: a streaming lexer is about 4 KB (`json5_lex` is 6 KB of named bodies today), the members about 5 KB, the doors about 1 KB |
| device-requires | 1 door; the open's own reading of the config, called, not copied; a facility bit per endpoint kind; a JSON answer of under 200 bytes | 44,000 / 30,305 | 4,000 | 4,000 | the door 0.5 KB, the reading a call, the facilities a few dozen bit operations (1 KB), the writer of the answer 1 KB, the refusal reasons static text; margin |
| shared-key-ids | 2 doors; the dictionary (ids and keys checked unique, sorted); lookup both ways; each link's form; the cheapest wire form at a send, a reply's mirror of its query, the receive's second space | 27,720 / 24,392 | 11,000 | 10,000 | dictionary and its checks about 3.5 KB, the lookups 0.5 KB, the forms 1 KB, the send's choice and the reply's mirror as one body each about 3 KB, the receive 1 KB, doors 1.5 KB |
| time-base | 5 doors; a counted hold of the program's `(context, now_ns, drop)`; the session's clock read through it; the program's word waking the read; the open's sleep with app-transport | 21,740 / 21,504 | 5,000 | 5,000 | doors 1.5 KB, the hold 1 KB, the read one indirect call, the word's watch 1.5 KB; the open's sleep is app-transport's (its row has the time base off) |
| remote-declaration-watch | 2 doors; a watch row with the program's closure and a count of what it lost; one hook where the dispatch takes a peer's declaration or retraction, naming the peer's zid; the telling of what each peer holds when a watch is declared | 14,956 / 14,068 | 7,000 | 7,000 | doors 1 KB (4.1 KB today, the engine's declare inlined into its one door, and the drop), the row 1 KB, the hook 2 KB, the replay 2 KB, margin |
| e2e-supervision | 14 doors over the program's table of streams; the poll (each stream's deadline, the start delay, the two gates, the counts); the loss callback; an optional task | 13,624 / 12,840 | 8,000 | 8,000 | doors about 3.5 KB (14 of about 250 bytes), the supervisor 3 KB, the task 1 KB on the runtime's own threads |

The eight budgets sum to 93 KB on x64 (config-document's includes config-policy's) against 272 KB
today. A Linux row of the same doors (`pico-api-coop-nostd` with one door) is the same code: the
same budgets hold it, less the 12 bytes of `.pdata` per body it has no counterpart of.

### 7.3 Steps

Each lands alone, behind M0 for the estimates marked "per M0".

| step | door | change | bytes x64 (estimate) | speed | held by |
|---|---|---|---|---|---|
| **M0** | all eight | each door's row built as 2.5's like-for-like line plus `,abi/<door>`, with its PDB, and its bodies diffed against the base row's by the PDB reader of lane dll-explain (`size_ledger_gate.py --explain --dll`, `docs/c-abi-migration/dll-explain.md`), not a second reader: which bodies are new and which grew; recorded in 7.1 before the door's first step lands | none | none | the readings it records |
| **DR1 (this lane, `6a542c3d97`, `a11c174543`)** | device-requires | facility sets as one bit set over the vocabulary (`Facilities`, a `u16` whose bits follow the words' sorted order), walked in that order; the answer's JSON and the serial and vsock reasons written by `push_str`, no `format!`, no ordered map; a grammar refusal's reason keeps its `Debug` text until DR2 takes that reading out of the door's reach; `DeviceRequires::all_of`, which no C door calls, keeps its ordered sets | -8 to -14 KB | none (run once per call) | `facilities` tests: the bits against the words, each case's sets, the JSON's text byte for byte |
| **DR2 (this lane, `77dcaffe17`)** | device-requires | a link's kind read off the engine's own reading (`Locator::kind`, `wz-runtime-coop`, defined in every build whatever kinds it carries), so the door no longer reads an endpoint again by the grammar of every scheme (`read_any_endpoint`, whose refusal formats the grammar's error by `Debug`); a serial line answers `facilities::serial_reading`, the reason that grammar gives | -3 to -8 KB | none | `locator_kind_tests`, `a_serial_line_read_by_its_reader_is_the_same_reason`, the door's tests |
| **DR3 (this lane, `e8dbef9a24`)** | device-requires | `open_request` (`wz-capi-pico/src/session.rs`) split into the open's reading, `read_open`, which acts on nothing (the mode, the stated id, the program's transport, the TLS material, the policies and limits, the key ids, the locator a build without a scout cannot open without, the role, the group rule, each stated unicast endpoint) and returns one value or the step that refused (`OpenRefused`, whose `code` `z_open` answers and whose step the door names), and the acts that follow it (the process pools reserved, the scout and the judgement of its answer, the session's place); the door calls the reading and answers from it, so the order is `z_open`'s by construction: the program's transport before the TLS material. The door now also refuses what it read apart and let through: a stated id pico's reader cannot take, key ids the build refuses, a locator the program's transport does not carry, the TLS material on the cooperative engine's Mbed TLS build (its gate was the tokio links' only); a `scout-mcu` build is answered as one that scouts. `z_open` refuses the role, a group without the multicast transport and a config with no locator in a build without a scout before any pool is reserved, any scout runs or the tokio engine's place is taken, and the key ids before the pools. In a build without the door the reading has one caller and is held inline (`cfg_attr(device-requires, inline(never))`, moved from `resolve_open`, which the reading now holds inline) | -1 to -4 KB in the device-requires row, per M0 (the door had called the same bodies; what goes is its own refusal chain); none in the zenoh-pico preset | none | `read_open_tests` (the first step that refuses, each step's code, the steps a build lacks); `against_the_open`: `a_stated_id_the_open_refuses_is_refused_with_its_code`, and `a_config_refused_for_its_transport_is_refused_before_its_tls_material_is_read` (door and `z_open`, with the same config over the system's transport refused for its TLS file as the control; built with `app-transport`, `config-document` and `tls-mbedtls`, or on the tokio engine) |
| TB1 | time-base | the session's clock one value read by one out-of-line body: the host's clock is a time base whose read is the host's (a `(context, now)` pair), so no enum arm is cloned, dropped or matched in the engine's generic bodies | -6 to -12 KB, per M0 | one indirect call per clock read, in builds with the door only | the time base tests (`time_base.rs`), the open of a session on each clock |
| TB2 | time-base | the program's word through one slot of the time base's room read by the read's wait, not an `Arc<dyn ClockMoves>` with a lock of its own | -1 to -3 KB | none | `clock_moves_tests` |
| AT1 | app-transport | the program's links one kind of the host's stack (the per-kind dispatch where a stream and a datagram link differ gains one arm), not `EitherLinks` over two stacks around every engine body | -15 to -25 KB, per M0 | none on the host's links (no second arm at their sites) | the app transport doors' tests and the engine's tests over app links |
| AT3 (landed with AT1, `56583e681f`) | app-transport | the links' waits (`wait_writable`, `wait_for_room`, `wait_readable`, `wait_parked`, 6 KB) through the runtime's link waits, as every other link kind's; landed as one body, `until` over `wait_parked`, which stays as the program's links' wait of one link (`feature-cells.md` 3.10 R2) | -3 to -5 KB; read -2,976 on the x64 release DLL | none | the would-block and writable tests of `app_link` |
| AT4 (dropped, below) | app-transport | the receive ring that grows (`RxRing::grow_for`) a row of the region sized by the link's batch | -0.5 to -1 KB; no allocation after open | none | the no-heap-after-open test with the door |
| CP1 | config-policy | the names of the policies, values and profiles as one string and a table of `(offset, length)` | .rdata -3 to -5 KB on x64, -1 to -2 KB on x86 | none (run at a door and at open) | the name lookup tests of `policy_binding` |
| CP2 | config-policy | each field's `select_*` as one select over a domain table, not a body per field inlined into the open | per M0 | none | `policy_document` resolution tests |
| CD1 | config-document | one pass of the lexer over the document into the statements the resolver composes; `compose_document` and `compose` (3.3 and 2.1 KB) one body | -4 to -7 KB | none | `config_policy` document tests, `policy_document` tests |
| SK1 | shared-key-ids | the send's key-wire choice and the reply's mirror each one out-of-line body the send paths call | -4 to -8 KB, per M0 | one call per send under a dictionary, in builds with the door only | `shared_key_ids` tests, the engine's tests of the shared form |
| RW1 | remote-declaration-watch | per M0: the registry's and the dispatch's hooks (the rest, 9 KB) read body by body before a step is written | per M0 | none | the `decl_watch` tests of the engine and the doors |
| ES1 (dropped, below) | e2e-supervision | the supervisor's task on the runtime's task (`zext_stream_supervisor_start_task` 2,521) | -1.5 to -2 KB | none | `stream_supervision` task tests |

Two candidates read from the bodies' names were dropped on reading their source: the five
`AppTransport::with` closures are each the one table method a call of the program makes, inlined
into its one locked call (`wz-session-core/src/app_transport.rs`), and the size of
`zext_declare_declaration_listener` is the engine's `declare_decl_watch` inlined through the port into its
one caller; neither is a fact held twice.

Two steps of the table were dropped on reading their source, their premise false:

- **ES1.** The supervisor's task is already a thread of the host's own pool
  (`wz_host_sync::spawn_fn`, `wz-capi-pico/src/stream_supervision.rs`), and a supervisor belongs
  to no session (`zext_stream_supervisor_new` takes the program's table and clock, no session), so
  there is no runtime whose task it could run on. What `zext_stream_supervisor_start_task` holds is
  that thread's start, its stop pair and the period's wait, the door's own work.
- **AT4.** A link's receive ring takes its bound's storage with the link's row
  (`rx_capacity`, `wz-session-core/src/app_link_table.rs`); only a link whose queue the session's
  limit `app_link_queue_bytes` states unbounded starts empty and grows (`RxRing::grow_for`), which
  is what that statement asks for. Bounding it by the link's batch would refuse bytes the statement
  admitted; whether a build with no heap after the open should refuse the unbounded statement at the
  open is a ruling of the limit's, not a step of this door.

Expected ends, from the middle of each door's estimates (the steps "per M0" counted at their middle
too, their overlap with the rest not removed): device-requires 44 to about 25 KB (DR1 to DR3; DR3's
estimate read down once its source showed the door already called the open's bodies),
time-base 22 to about 11 KB, app-transport 70 to about 45 KB, shared-key-ids 28 to about 22 KB,
config-policy 25 to about 21 KB with CP1 alone; for remote-declaration-watch and, ES1 dropped,
for e2e-supervision no step is estimated before M0. None reaches its budget by these steps
alone; what is left past them is what M0 reads in the rest column, and each door's next steps are
written from that reading.
