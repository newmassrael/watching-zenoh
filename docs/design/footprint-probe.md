# Footprint lanes measured on a probe of the facade

Status: done, 2026-12-09. The four steps of section 6 are made; Layer F measures the probe.

## 1. What is asked

Layer F (`scripts/measure-codec-footprint.sh`) judges the codec catalog by the size of a binary
built under a profile: the baseline (`preset-ap-client` of the `wz` facade), the baseline
without each codec and every feature that pulls it, the baseline without every codec, and the
handshake-only profile. Four of those lanes never produced a number: `minus-codec-frame`,
`minus-codec-declare`, `minus-all-codecs` and `handshake-only`. The binary measured,
`wz-ap-demo`, does not compile under them, and a pinned list (`UNMEASURABLE_LANES`) passed them
over as green. Every lane of the catalog is to produce a number, and a lane that does not is red.

## 2. Why the demo is not the subject

`wz-ap-demo` is an application: it uses the product's features (reconnect, liveliness, the
observer's remote tables) because it demonstrates them, so it has no reason to compile under a
profile that removes them, and a profile it does not compile under has no number. Gating the
demo's code on its own features does not help: a footprint build passes `wz/<feature>` alone,
so every feature of the demo is off in every lane, the baseline included, and gating a path on
one would take it out of the baseline too. The subject of a size delta has to be a binary whose
code differs between two profiles by exactly the public surface the two profiles differ by.

## 3. The probe

A binary crate, `crates/wz-footprint-probe`, depending on `wz` with no default features, like
the demo. Its `main` reaches the facade's public API, and each call that a feature adds is
compiled where that feature is ON IN THE FACADE, read as the facade's build resolved it:

- `wz`'s manifest gains `links = "wz-facade"` and its build script writes the features its
  build holds (`cargo::metadata=features=<names>`, read off its manifest's `[features]` keys
  and the build's `CARGO_FEATURE_*` variables, as `wz-ap-demo/build.rs` reads its own);
- the probe's build script reads `DEP_WZ_FACADE_FEATURES` and writes
  `cargo::rustc-cfg=wz_feature="<name>"` for each, with `rustc-check-cfg` naming every feature
  of the facade's manifest as a value, so a misspelled gate is a warning and `-D warnings` a
  failure;
- the probe gates each call on `#[cfg(wz_feature = "<name>")]` of the feature that adds the
  item it calls. A feature unified on by another one is on for the probe too, so the probe never
  leaves out a call the facade could have served.

The calls are reached from `main` behind a condition the optimizer cannot read (the argument
count), so they are linked and not run: the measurement is of what links, which is what the
catalog claims a feature removes. The probe opens a client session over the profile's links,
and under each consumer feature of `preset-ap-client` makes the one call that feature exposes
(declare a subscriber, a queryable, a token; put, delete, get; a liveliness get and subscriber;
reconnect; a matching listener; active scouting). Plumbing features (links, batching, codecs)
have no call of their own and are reached through the session.

## 4. What moves in Layer F

- `BIN_NAME` becomes the probe. The demo is not built by Layer F at all.
- Every floor of `CODEC_DELTA_FLOOR`, every witness of `CODEC_ELISION_WITNESS` and every
  entry of `CODEC_UNREACHED` was measured on the demo. They are re-read on the probe's first
  run in one commit: a witness the probe's baseline does not define fails as WITNESS MISSING
  until the probe reaches it, which is how a missing call is found by name.
- The probe reaches active scouting, so `codec-scout` and `codec-hello` carry a floor and a
  witness like every other codec and `CODEC_UNREACHED` is gone: a codec the probe does not
  reach is a call missing from the probe, found by its witness, not an entry to pin.
- The two whole-catalog lanes keep their judgement (they built; a DEFECT is a library that did
  not), with a number now.
- `UNMEASURED` stays the verdict of a lane whose binary does not compile: with the probe that is
  a probe call gated on the wrong feature, a defect of the probe and red.

## 5. What holds the probe honest

- It compiles under every lane of the catalog: the lanes are its `cargo check` matrix. A call
  whose gate is too wide fails to compile in the lane that removes its feature.
- A call whose gate is too narrow (left out where its feature is on) is found by the witness and
  floor of the codec it reaches, which read the elision by name and by bytes.
- `rustc-check-cfg` refuses a `wz_feature` value the facade does not declare.

## 6. Order of the work

1. The UNMEASURED verdict: a SKIP lane fails, the pinned list is gone, the script has a selftest
   run as its own leg (landed with this document's first commit).
2. `links` and the features metadata on `wz`; the probe crate with its build script.
3. The probe's calls, checked under every lane's feature list.
4. Layer F measures the probe; the floors, witnesses and unreached entries re-read on its first
   run, in one commit with the numbers.

## 7. Open questions

- The facade's `links` key makes `wz` the one package of a graph with that name: two versions
  of `wz` in one graph would be refused. Nothing in the workspace links two.
- The first probe run is a measurement a release build makes; it is run where builds run, and
  its numbers come back for step 4.
