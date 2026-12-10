# The end-to-end profile in its compiled form

Status: design, 2026-12-08, adopted by the coordinator's ruling (section 7). Size lane. Nothing here was built or
measured; every byte is a procedure of the libraries run 47994178989 kept (`88c2ab6ef5`, Windows
x64, `host-peer-admin` with each door, their PDBs) and every range an estimate.

## 1. What the doors carry

`zext_e2e_receiver_new`, `zext_e2e_sender_new` and `zext_message_catalog_new` take their
profile, and the catalog its messages, as JSON5 text at run time
(`crates/wz-capi-pico/src/e2e_receiver.rs`, `e2e_sender.rs`, `message_catalog.rs`). So each
library that carries one carries the reader of that text:

| reader | receiver | sender | catalog |
|---|---:|---:|---:|
| `wz_app_schema::e2e_profile` (the profile's fields, CRC, length, counter, slot, rules, expected values, frame, cell) | 22,046 | 22,046 | 32,354 |
| the JSON5 tree parser and lexer (`json5`, `json5_lex`) | 7,189 | 7,189 | 7,189 |
| `json_doc`'s pointer reads | 4,805 | 4,805 | 3,966 |
| `text_out`'s refusal texts | 3,323 | 3,357 | 3,409 |
| `segment_profile` and `catalog_plan` (the catalog's other documents) | 0 | 0 | 17,830 |

The release carries every capability (the owner's ruling of 2026-12-03), so it carries one reader
of each document, shared by the three doors (`Profile::from_tree` 10,397 B, one body, in its PDB);
each door's row of `deploy/pico_host_ceiling.json` carries it whole.

## 2. The structure

The profile is a fact of the deployment, known when its program is built: the ECU's message set,
the CRC and counter it states. Its reading is a partial evaluation the build can do (the owner's
ruling of 2026-11-29: a static document is compiled by SCE, and what is adopted is what the
reading shows smaller). Two forms over one model:

1. **The compiled profile.** `wz_app_schema::e2e_profile::Profile` (and the catalog's
   `CatalogPlan`) laid out as a `#[repr(C)]` table of fixed rows: fields as (offset, bits,
   name index), the CRC engine as its parameters, the counter, the slot, the rules and the
   expected values as rows. SCE's static-document compiler (or, until it can, the host tool
   `wz-app-schema`'s own reader run at build time) emits it as a C array of bytes with a version
   word and its length. The library reads it by one validator: the version, each row's bounds, the
   cross-references the JSON reader judges (a field named twice, a CRC over a field it covers),
   with the refusals' words unchanged.
2. **The JSON door**, as today, a capability of its own (`e2e-profile-json`), whose reader writes
   the same table. A build that names only the compiled door carries no JSON5 reader for it.

New doors, beside the JSON ones and with the same options and refusal contract:
`zext_e2e_receiver_new_compiled(this_, const uint8_t *profile, size_t len, expected, options,
refusal)`, `zext_e2e_sender_new_compiled` and `zext_message_catalog_new_compiled`. The
compiled bytes are borrowed for the call only: the door copies the rows it keeps, as it keeps the
parsed profile now.

## 3. What it returns

| build | returns | est. B |
|---|---|---:|
| a door's row (the door over `host-peer-admin`), the compiled door alone | the JSON5 reader and the profile's text reader, less the validator (2,000 to 4,000) | -30,000 to -36,000 (receiver, sender); -48,000 to -56,000 (catalog with its two other documents) |
| the release, if the owner rules it ships the compiled doors without `e2e-profile-json` | one reader of each document and the JSON5 parser where no other door reads JSON5 (`config-document` does: section 4) | -35,000 to -45,000 |
| the release, keeping both doors | the validator added | +2,000 to +4,000 |

## 4. Contracts and what is the owner's

- **ABI.** Three new entries, `zext.h`'s surface; the JSON doors unchanged where
  `e2e-profile-json` is built. Adding them is the owner's ABI permission (`zext-abi-extensibility.md`).
- **The release.** Whether the release keeps the JSON doors is the owner's: the ruling of
  2026-12-03 says the release carries every capability, so a release without
  `e2e-profile-json` amends it. The JSON5 parser stays in the release while `config-document`
  reads a config's `zext/e2e` (`dfcd60fab0`), so only the profile's own readers leave it.
- **Adoption by reading.** Each step lands when the four Windows rows (receiver, sender, catalog,
  the release) read what this note says, on the run that lands it.

## 5. Steps

| step | change | crates | est. B |
|---|---|---|---:|
| C1 | the profile's model as fixed rows, written by today's reader (`Profile::from_tree` ends in the table) | wz-app-schema | about 0 |
| C2 | the validator and the compiled doors, behind `e2e-profile-compiled` | wz-app-schema, wz-capi-pico | +2,000 to +4,000 with both |
| C3 | `e2e-profile-json` a capability; the doors' rows read with the compiled door alone | wz-capi-pico, deploy | -30,000 to -36,000 a door |
| C4 | SCE emits the compiled profile from the document (its static-document compiler) | SCE, then wz's pin | 0 in the library |
| C5 | the catalog's documents the same way | wz-app-schema, wz-capi-pico | -48,000 to -56,000 its row |

## 6. Tests

The compiled and the JSON form of each document under `crates/wz-app-frame`'s sample profiles
read to one table (red if a row differs); each refusal of the JSON reader's tests has its compiled
counterpart refused with the same word; a compiled profile of another version is refused by name.

## 7. Ruling (coordinator, 2026-12-08)

- Adopted, with one way into an image: the profile's source is a Kconfig axis (`compiled` or
  `json`), and an image carries the door of its choice alone. No image carries both, so the
  "keeping both doors" row of section 3 is not a build, and C2's "+2,000 to +4,000 with both" is
  not paid.
- The release carries the JSON doors, as the ruling of 2026-12-03 has it, and not the compiled
  ones. The return is in the presets that do not read JSON (the MCU ones): -30,000 to -36,000 a
  door's row.
- One validator, shared by both sources: the JSON reader ends in the table the validator judges.
- Order: after P8a and the P-series of `sessions-remainder.md`, when the DLL's shipping work is
  idle.
