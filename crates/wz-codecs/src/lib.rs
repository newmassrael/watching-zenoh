// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Generated wire codecs for the watching-zenoh Phase B5 codec set.
//!
//! Each `mod <stem>` block `include!`s the sce-codegen Rust output for
//! the matching `sources/codecs/<stem>.scxml` file. R311y22: that output
//! is COMMITTED under `out/wz-codecs/<stem>.rs` (resolved via
//! `env!("CARGO_MANIFEST_DIR")`), so this crate has no build script of its
//! own and pulls no libxml2/SCE toolchain. `xtask` (scripts/regen-codegen.sh)
//! regenerates the committed files from the SCXML SSOT and the CI regen-diff
//! lane enforces committed == regenerated. Manual edits to `out/**` are
//! forbidden.
//!
//! The second half of that sentence is true again, and was not for a long
//! stretch. R2196 (open-debt item 530) found it FALSE: the forge runtime this
//! crate links had a build script that pulled SCE's XML codegen toolchain, and
//! native libxml2 with it, into the build closure whether or not codegen ran.
//! R2105 had corrected the same claim in `run-ci.sh` and `xtask/src/main.rs`
//! and not reached the two sites that make it about the crate that chain ran
//! through. The SCE pin of R3009 dropped the toolchain from that build script;
//! `cargo metadata --all-features` no longer reaches `libxml` from this crate,
//! and `scripts/lib/prose_build_closure_gate.py` holds the sentence above to
//! that closure.
//!
//! The codegen output references sibling modules with
//! `use super::X::Y;`, so all stems are declared at the same level in
//! this lib.rs (NOT nested) — that puts every codec module as a
//! direct child of the crate root, matching the codegen's `super::X`
//! lookup target.
//!
//! Walking-skeleton scope (R40): only the §6 payload trio (`msg_put`
//! / `msg_del`) and their dependency chain are wired. The full B5
//! codec catalog lands incrementally as Layer 3 wire-interop coverage
//! expands.
//!
//! R311aq — MCU `no_std + alloc` lands ahead of the lwip runtime
//! crate. The crate is `#![no_std]` unconditionally; the `alloc`
//! feature (default-on) pulls `extern crate alloc;` so generated
//! codec code referencing `alloc::vec::Vec` / `alloc::string::String`
//! resolves. `sce-forge-runtime` is imported `default-features = false`
//! with the `alloc` feature forwarded, so the baseline `no_std`
//! contract holds. Each `pub mod` block re-exposes the alloc-prelude
//! items (`String` / `ToString`) that the generated code references
//! unqualified — `Vec` already arrives via a codegen-emitted
//! `use alloc::vec::Vec;` at the top of each generated file but
//! `String` / `ToString` do not, so the host scope supplies them
//! (standard alloc-consumer pattern; not a codegen edit). Hosted
//! callers (wz-runtime-tokio + wz-ap-demo) see no behavioural
//! delta — they already pulled the default `alloc` feature; MCU
//! cross-compile lanes (Layer G.3) now build the same source against
//! `thumbv7em-none-eabihf` and the wider ARMv7-E / ARMv8-M / RISC-V
//! IMAC target catalog.
//!
//! Clippy policy: the entire crate body is sce-codegen output —
//! clippy lints on the generated code's style (unnecessary casts,
//! redundant binding patterns, etc.) are SCE template authoring
//! concerns, not consumer-tunable. `#![allow(clippy::all)]` here
//! silences clippy for the include!()-pasted modules while the
//! workspace's rustc `warnings = "deny"` policy stays in force
//! (rustc warnings ARE consumer-actionable; clippy style nits on
//! generated code are not).

#![no_std]
#![allow(clippy::all)]

#[cfg(test)]
use wz_test_panics as _;

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(test)]
extern crate std;

// R311tf — the typed `WhatAmI` node role, the SSOT for the role byte across the
// session layer, the routing graph, and the runtime driver. Hand-written (not
// codegen), so it sits outside the `#![allow(clippy::all)]` intent — but the
// crate-level allow still covers it; rustc `warnings = "deny"` keeps it honest.
pub mod whatami;

/// The chain hook of a reader that observes the traffic and takes no part in it: a capture, an
/// analyzer, a test that reads a frame to compare it.
///
/// A chain whose document states its admission refuses, in a participant's read, the entries a
/// participant must refuse. An observer reports what the peer sent, so it reads every entry and
/// leaves the verdict to whoever asks it: what it admits is its cursor's
/// (`SceCursor::observing`, or [`read_judged_by`] with no set), and this hook takes every entry
/// it is shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Observer;

impl<'f, E: ?Sized> sce_forge_runtime::codec::ChainHook<'f, E> for Observer {
    #[inline(always)]
    fn entry(
        &mut self,
        _site: sce_forge_runtime::codec::ChainSite,
        _entry: &E,
        _bytes: &'f [u8],
    ) -> Result<(), sce_forge_runtime::codec::EntryRefused> {
        Ok(())
    }
}

/// An observer's read reads no body of a known entry, so nothing is shown here.
impl<'f, B: ?Sized> sce_forge_runtime::codec::BodyHook<'f, B> for Observer {
    const SHOWS: bool = false;
}

/// What `read` reads from `cursor` with the entries of every chain it reaches judged by `set`, or
/// by none for an observer's read (`None`); the cursor then holds the admission it held before,
/// and the entry the read's admission refused (`SceCursor::refused`).
///
/// The codec runtime carries a read's admission in its cursor, so a read by rules of its own from
/// a cursor another reader goes on with is made here, and the reads after it are not judged by it.
#[inline(always)]
pub fn read_judged_by<'f, T>(
    cursor: &mut sce_forge_runtime::codec::SceCursor<'f>,
    set: Option<&'static sce_forge_runtime::codec::AdmissionSet>,
    read: impl FnOnce(&mut sce_forge_runtime::codec::SceCursor<'f>) -> T,
) -> T {
    let held = cursor.admission();
    *cursor = admitting(*cursor, set);
    let value = read(cursor);
    *cursor = admitting(*cursor, held);
    value
}

/// `cursor` judging by `set`, or observing where there is none.
#[inline(always)]
const fn admitting<'f>(
    cursor: sce_forge_runtime::codec::SceCursor<'f>,
    set: Option<&'static sce_forge_runtime::codec::AdmissionSet>,
) -> sce_forge_runtime::codec::SceCursor<'f> {
    match set {
        Some(set) => cursor.admitting(set),
        None => cursor.observing(),
    }
}

/// A read by a set of its own from a cursor another reader goes on with is judged by that set,
/// and the cursor holds its own after it.
#[cfg(test)]
mod judged_by {
    use super::Observer;
    use super::{read_judged_by, transport_frame_header::TransportFrameHeaderView, wire_const};
    use sce_forge_runtime::codec::{AdmissionSet, CodecError, SceCursor};

    /// A Frame's head whose chain holds an entry no document knows, marked mandatory.
    const WIRE: [u8; 3] = [wire_const::T_MID_FRAME | wire_const::FLAG_T_Z, 0x05, 0x1f];

    fn head(cursor: &mut SceCursor<'_>) -> Result<(), CodecError> {
        cursor
            .read_frame(|reader| TransportFrameHeaderView::read_with(reader, &mut Observer))
            .map(|_| ())
    }

    /// Turned red by a `read_judged_by` that reads by the cursor's own set, or that leaves the
    /// observer's on the cursor.
    #[test]
    fn an_observers_read_takes_the_entry_and_the_cursor_keeps_its_set() {
        assert_eq!(
            head(&mut SceCursor::new(&WIRE)),
            Err(CodecError::ChainEntryRefused)
        );
        let mut cursor = SceCursor::new(&WIRE);
        assert_eq!(read_judged_by(&mut cursor, None, head), Ok(()));
        assert_eq!(cursor.remaining(), 0);
        assert_eq!(cursor.admission(), Some(&AdmissionSet::DOCUMENT));
    }

    /// Turned red by a `read_judged_by` that reads by the cursor's own admission, or that drops
    /// the entry the read refused.
    #[test]
    fn a_participants_read_from_an_observers_cursor_refuses_the_entry() {
        let mut cursor = SceCursor::new(&WIRE).observing();
        assert_eq!(
            read_judged_by(&mut cursor, Some(&AdmissionSet::DOCUMENT), head),
            Err(CodecError::ChainEntryRefused)
        );
        assert!(cursor.refused().is_some());
        assert_eq!(cursor.admission(), None);
        assert_eq!(head(&mut cursor), Ok(()));
    }

    /// Turned red by a `read_judged_by` that gives the cursor back where it was lent when the
    /// read fails after its first bytes.
    #[test]
    fn a_read_that_fails_leaves_the_cursor_where_it_stopped() {
        let mut cursor = SceCursor::new(&WIRE);
        let failed: Result<(), CodecError> = read_judged_by(&mut cursor, None, |cursor| {
            head(cursor)?;
            head(cursor)
        });
        assert!(failed.is_err());
        assert_eq!(cursor.remaining(), 0);
        assert_eq!(cursor.admission(), Some(&AdmissionSet::DOCUMENT));
    }
}

/// R311y640 (§1.1w) — the runtime primitives a consumer needs to DRIVE the
/// codecs this crate exposes, re-exported so driving one does not require a
/// second dependency edge on the SCE runtime.
///
/// Every `decode` in this crate takes an `SceCursor` and every owned byte field
/// is an `SceByteBuf`, so a caller that holds bytes and wants a typed value
/// already needs both. `wz-capture` hit exactly that wall reading a `Query`'s
/// value out of its ext body: the bytes were in hand and the codec that reads
/// them was one module away, but the cursor to feed it was not nameable. Naming
/// the two here rather than adding `sce-forge-runtime` to each consumer's
/// manifest keeps the codec ABI and the means of driving it in ONE place —
/// which is also the version the codecs were generated against, and so cannot
/// drift from them the way an independently-pinned dependency could.
///
/// Deliberately NARROW: the four names that read or write a codec's own bytes,
/// not the runtime. A consumer needing more of it has a different relationship
/// with SCE than "reads and writes the wire", and should say so in its own
/// manifest.
///
/// The bound a function generic over the profile a message was decoded into
/// carries is no longer a runtime name: since SCE's ADR 0077 section 7 each
/// codec has its own, `{Codec}Storage` in the codec's module
/// (`fn f<S: push::PushStorage>(p: &PushOwned<S>)`), and a decode or a
/// projection bounds on `{Codec}From<'f>` beside it. The consumers that need to
/// be generic name it there, so nothing of the runtime is re-exported for them.
pub use sce_forge_runtime::codec::{SceByteBuf, SceCursor, SceSink};

/// The `alloc`-only append sink, beside the three above for the same reason:
/// a caller assembling a nested body (an ext whose payload is itself a
/// length-prefixed field) has to WRITE a VLE, and hand-rolling base-128 at the
/// call site is the copy that drifts from the reader it must round-trip with.
#[cfg(feature = "alloc")]
pub use sce_forge_runtime::codec::VecSink;

/// The type every `bytes`, `string` and list field of a codec is held in, a
/// container within the field's bound (SCE ADR 0077 section 3), beside the names
/// above for the same reason: a value built by hand makes each such field
/// through it (`Bounded::new(slice)`, or `Bounded::from_slice(bytes)?` for an
/// owned one), and a caller that names none of the runtime cannot build one.
pub use sce_forge_runtime::codec::Bounded;

/// The option a field its gate can leave out is held in (SCE ADR 0180) and the
/// borrowed bytes and text a lent value's byte and string fields hold, for the
/// same reason: a value built by hand fills a gated field through
/// `Maybe::some(value)`, a byte field through `Bytes::try_from(bytes)` and a
/// string field through `Text::try_from(text)`.
pub use sce_forge_runtime::codec::{Bytes, Maybe, Text};

/// The list a lent value's repeated field holds, filled by hand through
/// `BoundedList::try_from_iter(entries)`; its capacity and storage are the
/// field's, so a caller names neither.
pub use sce_forge_runtime::portable::BoundedList;

/// The two refinements a grouped field is held in, for the same reason: a Put's
/// chain in the arm of its payload's layout (`Chain::new(list)`, which refuses a
/// list holding the arm's own marker), and a Linkstate's links and weights of one
/// count (`Aligned::new(links, weights)`).
pub use sce_forge_runtime::codec::{Aligned, Chain};

/// The heap profile, for the same reason: a codec `Inline` does not hold has no
/// default profile, so a caller with an allocator names this one
/// (`{Codec}Owned<Heap>`, `try_into_owned_in::<Heap>()`) without naming the
/// runtime crate.
#[cfg(feature = "alloc")]
pub use sce_forge_runtime::codec::Heap;

// Re-exposes the alloc-prelude items the SCE codegen emits without
// fully-qualifying. Invoked at the head of every `pub mod` block so
// the `include!()`-pasted generated code resolves `String` and
// `ToString`. `Vec` is omitted because the codegen already emits its
// own `use alloc::vec::Vec;`; `unused_imports` is allowed because
// codec modules that do not reference `String` (e.g. `timestamp`,
// `encoding`) would otherwise trip the workspace `warnings = "deny"`
// policy.
macro_rules! codec_alloc_prelude {
    () => {
        #[cfg(feature = "alloc")]
        #[allow(unused_imports)]
        use alloc::string::{String, ToString};
    };
}

// R311br — multi-module same-feature gating helper. Used by the
// codec-declare (10 modules), codec-response (3 modules), and
// codec-request (2 modules) families so the same `#[cfg(feature =
// "codec-X")]` attribute is authored once instead of repeated on
// each sibling `pub mod` block. Reduces the per-file cfg-site count
// from 28 -> 14 (counted by `grep 'cfg(feature' src/lib.rs`),
// closing the R311bp 부채 #7 line item.
//
// The expansion is per-module verbatim — each entry still gets its
// own `pub mod $name { codec_alloc_prelude!(); include!(...) }`
// block with the same `#[cfg(feature = $feature)]` attribute the
// non-grouped sites carry. Cargo feature behaviour is byte-
// identical; the audit-trace cfg-site count drops because the
// attribute is now authored inside the macro definition (one
// `cfg(feature = ...)` line for the macro itself) rather than
// repeated at every sibling module.
macro_rules! codec_group {
    ($feature:literal, [ $( ($name:ident, $file:literal) ),+ $(,)? ]) => {
        $(
            #[cfg(feature = $feature)]
            pub mod $name {
                codec_alloc_prelude!();
                include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../out/wz-codecs/", $file));
            }
        )+
    };
}

pub mod timestamp {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/timestamp.rs"
    ));
}

// The bodies of the extensions a chain that states its admission reads by a codec of their own:
// the timestamp of a network message, and the source info of a message body with the entity it
// names.
pub mod timestamp_ext {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/timestamp_ext.rs"
    ));
}

// The wire expression an undeclaration carries in its chain, and the body its admission reads it
// by. Ungated: the admission the undeclarations share reads it from `shared_bodies`, which every
// build compiles, so a build without `codec-declare` names it too.
pub mod wire_expr_ext {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/wire_expr_ext.rs"
    ));
}

pub mod wire_expr_ext_body {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/wire_expr_ext_body.rs"
    ));
}

pub mod entity_global_id {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/entity_global_id.rs"
    ));
}

pub mod source_info {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/source_info.rs"
    ));
}

pub mod source_info_ext {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/source_info_ext.rs"
    ));
}

pub mod encoding {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/encoding.rs"
    ));
}

pub mod ext_unit {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/ext_unit.rs"
    ));
}

pub mod ext_zint {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/ext_zint.rs"
    ));
}

pub mod ext_zbuf {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/ext_zbuf.rs"
    ));
}

// The vectors crc32.scxml states (`<sce:test-vector>`), as SCE emits them beside the
// codec (`xtask regen`): the Rust half of the rows Layer Bc runs against the C11 emission.
// The module reads the codec through `super`, so it is declared beside it.
#[cfg(all(test, feature = "alloc", feature = "codec-serial"))]
mod crc32_test {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/crc32_test.rs"
    ));
}

// R311ns — zenoh-pico SERIAL-link frame CRC32 (algorithm kind). The
// `crc32` SCXML emits a free function (not a codec struct); the
// `serial_envelope` codec carries its 4-byte LE result as a field.
#[cfg(feature = "codec-serial")]
pub mod crc32 {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/crc32.rs"
    ));
}

// R311ns — serial-link pre-COBS frame envelope (codec kind):
// [header|len(2 LE)|payload(len)|crc32(4 LE)]. First wz codec with a
// fixed field after a length-ref field; requires SCE positional-
// validity codec path selection (SCE 57e06f1e9).
#[cfg(feature = "codec-serial")]
pub mod serial_envelope {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/serial_envelope.rs"
    ));
}

// R311ns — serial-link COBS stuffing/destuffing (algorithm kind,
// byte-buffer-build). `cobs_encode`/`cobs_decode` are free functions
// returning `Result<SceBytes<N>, CapacityExceeded>`. Mirrors pico
// _z_cobs_encode / _z_cobs_decode (encoding.c).
#[cfg(feature = "codec-serial")]
pub mod cobs_encode {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/cobs_encode.rs"
    ));
}

#[cfg(feature = "codec-serial")]
pub mod cobs_decode {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/cobs_decode.rs"
    ));
}

pub mod stream_envelope {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/stream_envelope.rs"
    ));
}

#[cfg(feature = "codec-close")]
pub mod close {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/close.rs"
    ));
}

// The vectors frame.scxml states (`<sce:test-vector>`), as SCE emits them beside the
// codec (`xtask regen`): the Rust half of the rows Layer Bc runs against the C11 emission.
// The module reads the codec through `super`, so it is declared beside it.
#[cfg(all(test, feature = "alloc", feature = "codec-frame"))]
mod frame_test {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/frame_test.rs"
    ));
}

#[cfg(feature = "codec-frame")]
pub mod frame {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/frame.rs"
    ));
}

// The vectors fragment.scxml states (`<sce:test-vector>`), as SCE emits them beside the
// codec (`xtask regen`): the Rust half of the rows Layer Bc runs against the C11 emission.
// The module reads the codec through `super`, so it is declared beside it.
#[cfg(all(test, feature = "alloc", feature = "codec-fragment"))]
mod fragment_test {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/fragment_test.rs"
    ));
}

#[cfg(feature = "codec-fragment")]
pub mod fragment {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/fragment.rs"
    ));
}

#[cfg(feature = "codec-scout")]
pub mod scout {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/scout.rs"
    ));
}

#[cfg(feature = "codec-init-body")]
pub mod init_body {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/init_body.rs"
    ));
}

#[cfg(feature = "codec-open-body")]
pub mod open_body {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/open_body.rs"
    ));
}

#[cfg(feature = "codec-join")]
pub mod join {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/join.rs"
    ));
}

// The vectors locator.scxml states (`<sce:test-vector>`), as SCE emits them beside the
// codec (`xtask regen`): the Rust half of the rows Layer Bc runs against the C11 emission.
// The module reads the codec through `super`, so it is declared beside it.
#[cfg(all(test, feature = "alloc"))]
mod locator_test {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/locator_test.rs"
    ));
}

pub mod locator {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/locator.rs"
    ));

    /// The longest locator string a no-alloc wz node DECODES from a message:
    /// the `locator` capacity `deploy/codec_node.yaml` gives the `node::Node`
    /// profile. The protocol's bound is wider (`sources/codecs/locator.scxml`
    /// `sce:max-size`, a `u8` length); a producer (e.g. the linkstate graph)
    /// caps against this ONE value rather than hand-copying the literal,
    /// because a no-alloc wz receiver decodes a locator inline at this capacity
    /// and refuses a longer one as `CapacityExceeded`. Keep in lockstep with
    /// the deploy file until codegen can emit it directly.
    ///
    /// It is not the length a node STORES a locator at once decoded, which is
    /// the session's own limit (`wz_session_core::caps::MAX_LOCATOR_LEN`, the
    /// deploy `MAX_LOCATOR_LEN` key, 64 by default and set per build): a
    /// locator of up to this many bytes crosses the wire and the decoder, and
    /// a receiver whose own limit is shorter refuses it where it would store
    /// it, and counts the refusal.
    pub const MAX_DECODED_LOCATOR_LEN: usize = 128;

    /// The maximum number of locators one node advertises: the linkstate
    /// `locators` capacity `deploy/codec_node.yaml` gives the `node::Node`
    /// profile. The protocol bounds the list by nothing; a producer caps the
    /// list against this so a no-alloc receiver, which stores it inline at this
    /// capacity, does not refuse it as `CapacityExceeded`. Keep in lockstep with
    /// the deploy file until codegen can emit it directly.
    pub const MAX_LOCATORS_PER_NODE: usize = 64;
}

#[cfg(feature = "codec-hello")]
pub mod hello {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/hello.rs"
    ));
}

pub mod ext_entry {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/ext_entry.rs"
    ));
}

pub mod ext_envelope {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/ext_envelope.rs"
    ));
}

// The whole transport messages, each the header, its body module above and the
// extension chain, under the gate of the body it embeds.
#[cfg(feature = "codec-init-body")]
pub mod transport_init {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/transport_init.rs"
    ));
}

#[cfg(feature = "codec-open-body")]
pub mod transport_open {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/transport_open.rs"
    ));
}

#[cfg(feature = "codec-close")]
pub mod transport_close {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/transport_close.rs"
    ));
}

#[cfg(feature = "codec-keep-alive")]
pub mod transport_keep_alive {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/transport_keep_alive.rs"
    ));
}

// The headers of the two transport messages whose payload is not a document
// of its own: a Frame's network messages end where the batch says (L5), and a
// Fragment's payload is a piece of a message reassembly puts together. The
// Frame header is ungated, as the extension entry it chains is: every build
// that sends a network message writes it, whether or not it reads Frames.
pub mod transport_frame_header {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/transport_frame_header.rs"
    ));
}

#[cfg(feature = "codec-fragment")]
pub mod transport_fragment_header {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/transport_fragment_header.rs"
    ));
}

// The multicast peer announcement, whole: header, the `join` body, the chain.
#[cfg(feature = "codec-join")]
pub mod transport_join {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/transport_join.rs"
    ));
}

// What a JOIN says of the life its node is in: the body of wz's own extension of it.
#[cfg(feature = "codec-join")]
pub mod join_life {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/join_life.rs"
    ));
}

// The batch of a compressing session: the batch header byte and the payload
// after it. Ungated: compression is a session feature, not a codec one, and the
// passive reader takes a batch apart on every build that decompresses.
pub mod compressed_batch {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/compressed_batch.rs"
    ));
}

// The transport OAM, whole: header, id, chain, then the body the header's
// encoding names. Ungated as the network `oam` is: the session reads it on
// every build with an allocator, under no `codec-*` feature.
pub mod transport_oam {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/transport_oam.rs"
    ));
}

// The two scouting messages, whole: header, the `scout` or `hello` body, the
// chain. Scouting ids collide with the transport ones, so these are read only
// off a scouting link.
#[cfg(feature = "codec-scout")]
pub mod scouting_scout {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/scouting_scout.rs"
    ));
}

#[cfg(feature = "codec-hello")]
pub mod scouting_hello {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/scouting_hello.rs"
    ));
}

// The element of a sliced payload: what `msg_put` repeats when its extension
// chain carries the shared-memory marker. A leaf, so it is declared before the
// module that imports it.
pub mod zbuf_slice {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/zbuf_slice.rs"
    ));
}

pub mod msg_put {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/msg_put.rs"
    ));
}

pub mod msg_del {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/msg_del.rs"
    ));
}

#[cfg(feature = "codec-keep-alive")]
pub mod keep_alive {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/keep_alive.rs"
    ));
}

pub mod wireexpr_local {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/wireexpr_local.rs"
    ));
}

pub mod wireexpr_nonlocal {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/wireexpr_nonlocal.rs"
    ));
}

pub mod wireexpr {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/wireexpr.rs"
    ));
}

codec_group!("codec-request", [(request, "request.rs")]);

// The Query body of a Request and the codecs only it imports. A build without `request-query`
// compiles none of them: its `request` names the Query only under that feature and crosses a
// Query body by its framing (SCE ADR 0072, amendment of 2026-12-15), so a use of these modules
// that the feature does not gate fails to compile instead of linking the Query readers back in.
codec_group!(
    "request-query",
    [
        // R3044 -- the Query's own extension entry and its ZBuf body, which `query`
        // imports: the body reads a value one way after a shared-memory marker and
        // another way otherwise.
        (query_value, "query_value.rs"),
        (query_value_zbuf, "query_value_zbuf.rs"),
        (query_ext_body, "query_ext_body.rs"),
        (query_ext_entry, "query_ext_entry.rs"),
        (query, "query.rs"),
    ]
);

#[cfg(feature = "codec-push")]
pub mod push {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/push.rs"
    ));
}

#[cfg(feature = "codec-response-final")]
pub mod response_final {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/response_final.rs"
    ));
}

pub mod oam {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/oam.rs"
    ));
}

pub mod interest_body {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/interest_body.rs"
    ));
}

pub mod interest {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/interest.rs"
    ));
}

codec_group!(
    "codec-response",
    [
        // The responder a Response's chain names, as its admission reads it.
        (responder_ext, "responder_ext.rs"),
        (reply, "reply.rs"),
        (err, "err.rs"),
        (response, "response.rs"),
    ]
);

codec_group!(
    "codec-declare",
    [
        (decl_final, "decl_final.rs"),
        (decl_kexpr, "decl_kexpr.rs"),
        (undecl_kexpr, "undecl_kexpr.rs"),
        (decl_subscriber, "decl_subscriber.rs"),
        (decl_queryable, "decl_queryable.rs"),
        (decl_token, "decl_token.rs"),
        (undecl_subscriber, "undecl_subscriber.rs"),
        (undecl_queryable, "undecl_queryable.rs"),
        (undecl_token, "undecl_token.rs"),
        (declare, "declare.rs"),
    ]
);

// The network message of any kind, read a record at a time (`NetworkMessageRecords`): each kind's
// arm is under the feature its codec is, so the module is in every build.
pub mod network_message {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/network_message.rs"
    ));
}

// The transport message of any kind, read by its dispatch (`TransportMessageView::dispatch_with`):
// each kind's arm is under the feature its codec is, so the module is in every build.
pub mod transport_message {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/transport_message.rs"
    ));
}

// A consumer that implements `transport_message::TransportMessageVisitor` writes each arm's method
// under this crate's feature of that arm, which the consumer's own features need not follow: a
// feature of this crate may be on by unification where the consumer's is off. Each macro below
// keeps the tokens it is handed where this crate's feature is on, and drops them where it is off.
#[cfg(feature = "codec-init-body")]
#[doc(hidden)]
#[macro_export]
macro_rules! when_codec_init_body {
    ($($t:tt)*) => { $($t)* };
}
#[cfg(not(feature = "codec-init-body"))]
#[doc(hidden)]
#[macro_export]
macro_rules! when_codec_init_body {
    ($($t:tt)*) => {};
}
#[cfg(feature = "codec-open-body")]
#[doc(hidden)]
#[macro_export]
macro_rules! when_codec_open_body {
    ($($t:tt)*) => { $($t)* };
}
#[cfg(not(feature = "codec-open-body"))]
#[doc(hidden)]
#[macro_export]
macro_rules! when_codec_open_body {
    ($($t:tt)*) => {};
}
#[cfg(feature = "codec-close")]
#[doc(hidden)]
#[macro_export]
macro_rules! when_codec_close {
    ($($t:tt)*) => { $($t)* };
}
#[cfg(not(feature = "codec-close"))]
#[doc(hidden)]
#[macro_export]
macro_rules! when_codec_close {
    ($($t:tt)*) => {};
}
#[cfg(feature = "codec-keep-alive")]
#[doc(hidden)]
#[macro_export]
macro_rules! when_codec_keep_alive {
    ($($t:tt)*) => { $($t)* };
}
#[cfg(not(feature = "codec-keep-alive"))]
#[doc(hidden)]
#[macro_export]
macro_rules! when_codec_keep_alive {
    ($($t:tt)*) => {};
}
#[cfg(feature = "codec-fragment")]
#[doc(hidden)]
#[macro_export]
macro_rules! when_codec_fragment {
    ($($t:tt)*) => { $($t)* };
}
#[cfg(not(feature = "codec-fragment"))]
#[doc(hidden)]
#[macro_export]
macro_rules! when_codec_fragment {
    ($($t:tt)*) => {};
}
#[cfg(feature = "codec-join")]
#[doc(hidden)]
#[macro_export]
macro_rules! when_codec_join {
    ($($t:tt)*) => { $($t)* };
}
#[cfg(not(feature = "codec-join"))]
#[doc(hidden)]
#[macro_export]
macro_rules! when_codec_join {
    ($($t:tt)*) => {};
}

// R311qm — P4 linkstate-peer topology codecs. `linkstate_link` is the
// bare-VLE-u64 element wrapper for the `links` repeat (SCE repeats only
// codec types, not scalars); `linkstate` is one LinkState entry
// (options flags + zid/whatami/locators/links); `linkstate_list` is the
// flooded LinkStateList batch. The generated `linkstate` module
// references `super::locator` (always-present top-level mod) and
// `super::linkstate_link`; all three sit at crate root so the codegen
// `super::X` lookups resolve. AP/full-node routing feature — gated off
// the MCU footprint.
codec_group!(
    "codec-linkstate",
    [
        (linkstate_link, "linkstate_link.rs"),
        (linkstate_weight, "linkstate_weight.rs"),
        (linkstate, "linkstate.rs"),
        (linkstate_list, "linkstate_list.rs"),
    ]
);

// The bodies the codecs above read or write alike, printed once (SCE docs/adr/0225, D6). Every
// codec names them as `super::shared_bodies`, so the module is under no codec's feature; a build
// that leaves out the codecs calling an item leaves that item uncalled, which is not dead code to
// remove but a body another form of the crate calls.
#[allow(dead_code)]
mod shared_bodies {
    codec_alloc_prelude!();
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/shared_bodies.rs"
    ));
}

/// The `Node` profile: what a wz node stores of every codec above (SCE ADR
/// 0077 section 7). A document's `sce:max-size` is the protocol's bound, what a
/// frame may say; `Node` holds each field inline at the capacity
/// `deploy/codec_node.yaml` gives it, or at its bound where it gives none.
/// Name it where a storing form was `Inline`: `{Codec}Owned<node::Node>`, and
/// `{Codec}In<Lent<'a, node::Node>>` for a decode that borrows bytes and holds
/// lists. Generated by `xtask regen` beside the codec modules, which it names
/// as `super::<codec>`, under the same feature gates.
pub mod node {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../out/wz-codecs/node.rs"
    ));
}

/// The lent form of every codec `Inline` does not hold, at the `Node` profile.
///
/// A codec that holds a list the protocol bounds by nothing (an extension
/// chain, a list counted by a `u64`) has no lent form at `Inline`. A decode
/// that borrows its frame must still not allocate, so the lists of these forms
/// are held inline at the capacity `Node` gives them, the capacity the old
/// bound had. Name `wz_codecs::lent::{Codec}<'a>` where a borrowed message was
/// `{Codec}<'a>`.
///
/// A codec such a message holds is lent at the same profile, so its child
/// codecs and the variants of its bodies are named here too: the parts of a
/// lent `Push` are `lent::Wireexpr<'a>`, `lent::ExtEntry<'a>` and
/// `lent::PushVariant<'a>`, not the `Inline` forms their modules name.
pub mod lent {
    use crate::node::Node;
    use sce_forge_runtime::codec::Lent;

    /// The lent `DeclFinal`.
    #[cfg(feature = "codec-declare")]
    pub type DeclFinal<'a> = crate::decl_final::DeclFinalIn<Lent<'a, Node>>;
    /// The lent `DeclKexpr`.
    #[cfg(feature = "codec-declare")]
    pub type DeclKexpr<'a> = crate::decl_kexpr::DeclKexprIn<Lent<'a, Node>>;
    /// The lent `DeclQueryable`.
    #[cfg(feature = "codec-declare")]
    pub type DeclQueryable<'a> = crate::decl_queryable::DeclQueryableIn<Lent<'a, Node>>;
    /// The lent `DeclSubscriber`.
    #[cfg(feature = "codec-declare")]
    pub type DeclSubscriber<'a> = crate::decl_subscriber::DeclSubscriberIn<Lent<'a, Node>>;
    /// The lent `DeclToken`.
    #[cfg(feature = "codec-declare")]
    pub type DeclToken<'a> = crate::decl_token::DeclTokenIn<Lent<'a, Node>>;
    /// The lent `UndeclKexpr`.
    #[cfg(feature = "codec-declare")]
    pub type UndeclKexpr<'a> = crate::undecl_kexpr::UndeclKexprIn<Lent<'a, Node>>;
    /// The lent `UndeclQueryable`.
    #[cfg(feature = "codec-declare")]
    pub type UndeclQueryable<'a> = crate::undecl_queryable::UndeclQueryableIn<Lent<'a, Node>>;
    /// The lent `UndeclSubscriber`.
    #[cfg(feature = "codec-declare")]
    pub type UndeclSubscriber<'a> = crate::undecl_subscriber::UndeclSubscriberIn<Lent<'a, Node>>;
    /// The lent `UndeclToken`.
    #[cfg(feature = "codec-declare")]
    pub type UndeclToken<'a> = crate::undecl_token::UndeclTokenIn<Lent<'a, Node>>;
    /// The lent `Declare`.
    #[cfg(feature = "codec-declare")]
    pub type Declare<'a> = crate::declare::DeclareIn<Lent<'a, Node>>;
    /// The lent `Reply`.
    #[cfg(feature = "codec-response")]
    pub type Reply<'a> = crate::reply::ReplyIn<Lent<'a, Node>>;
    /// The lent `Err`.
    #[cfg(feature = "codec-response")]
    pub type Err<'a> = crate::err::ErrIn<Lent<'a, Node>>;
    /// The lent `Response`.
    #[cfg(feature = "codec-response")]
    pub type Response<'a> = crate::response::ResponseIn<Lent<'a, Node>>;
    /// The lent `ResponseFinal`.
    #[cfg(feature = "codec-response-final")]
    pub type ResponseFinal<'a> = crate::response_final::ResponseFinalIn<Lent<'a, Node>>;
    /// The lent `Query`.
    #[cfg(feature = "request-query")]
    pub type Query<'a> = crate::query::QueryIn<Lent<'a, Node>>;
    /// The lent `Request`.
    #[cfg(feature = "codec-request")]
    pub type Request<'a> = crate::request::RequestIn<Lent<'a, Node>>;
    /// The lent `Push`.
    #[cfg(feature = "codec-push")]
    pub type Push<'a> = crate::push::PushIn<Lent<'a, Node>>;
    /// The lent `MsgPut`.
    pub type MsgPut<'a> = crate::msg_put::MsgPutIn<Lent<'a, Node>>;
    /// The lent `MsgDel`.
    pub type MsgDel<'a> = crate::msg_del::MsgDelIn<Lent<'a, Node>>;
    /// The lent `ExtEnvelope`.
    pub type ExtEnvelope<'a> = crate::ext_envelope::ExtEnvelopeIn<Lent<'a, Node>>;
    /// The lent `Oam`.
    pub type Oam<'a> = crate::oam::OamIn<Lent<'a, Node>>;
    /// The lent `Interest`.
    pub type Interest<'a> = crate::interest::InterestIn<Lent<'a, Node>>;
    /// The lent `Hello`.
    #[cfg(feature = "codec-hello")]
    pub type Hello<'a> = crate::hello::HelloIn<Lent<'a, Node>>;
    /// The lent `Linkstate`.
    #[cfg(feature = "codec-linkstate")]
    pub type Linkstate<'a> = crate::linkstate::LinkstateIn<Lent<'a, Node>>;
    /// The lent `LinkstateList`.
    #[cfg(feature = "codec-linkstate")]
    pub type LinkstateList<'a> = crate::linkstate_list::LinkstateListIn<Lent<'a, Node>>;

    /// The body of a lent `Declare`.
    #[cfg(feature = "codec-declare")]
    pub type DeclareVariant<'a> = crate::declare::DeclareVariantIn<Lent<'a, Node>>;
    /// The body of a lent `Reply`.
    #[cfg(feature = "codec-response")]
    pub type ReplyVariant<'a> = crate::reply::ReplyVariantIn<Lent<'a, Node>>;
    /// The body of a lent `Response`.
    #[cfg(feature = "codec-response")]
    pub type ResponseVariant<'a> = crate::response::ResponseVariantIn<Lent<'a, Node>>;
    /// The body of a lent `Request`.
    #[cfg(feature = "codec-request")]
    pub type RequestVariant<'a> = crate::request::RequestVariantIn<Lent<'a, Node>>;
    /// The body of a lent `Push`.
    #[cfg(feature = "codec-push")]
    pub type PushVariant<'a> = crate::push::PushVariantIn<Lent<'a, Node>>;
    /// The body of a lent `Oam`.
    pub type OamVariant<'a> = crate::oam::OamVariantIn<Lent<'a, Node>>;

    /// A keyexpr of a lent message.
    pub type Wireexpr<'a> = crate::wireexpr::WireexprIn<Lent<'a, Node>>;
    /// The arms of a lent [`Wireexpr`].
    pub type WireexprVariant<'a> = crate::wireexpr::WireexprVariantIn<Lent<'a, Node>>;
    /// The local arm of a lent [`Wireexpr`].
    pub type WireexprLocal<'a> = crate::wireexpr_local::WireexprLocalIn<Lent<'a, Node>>;
    /// The non-local arm of a lent [`Wireexpr`].
    pub type WireexprNonlocal<'a> = crate::wireexpr_nonlocal::WireexprNonlocalIn<Lent<'a, Node>>;
    /// An extension entry of a lent message's chain.
    pub type ExtEntry<'a> = crate::ext_entry::ExtEntryIn<Lent<'a, Node>>;
    /// The body of a lent [`ExtEntry`].
    pub type ExtEntryVariant<'a> = crate::ext_entry::ExtEntryVariantIn<Lent<'a, Node>>;
    /// The ZBuf body of a lent [`ExtEntry`].
    pub type ExtZbuf<'a> = crate::ext_zbuf::ExtZbufIn<Lent<'a, Node>>;
    /// The encoding of a lent message.
    pub type Encoding<'a> = crate::encoding::EncodingIn<Lent<'a, Node>>;
    /// The timestamp of a lent message.
    pub type Timestamp<'a> = crate::timestamp::TimestampIn<Lent<'a, Node>>;
    /// The body of a lent [`Interest`].
    pub type InterestBody<'a> = crate::interest_body::InterestBodyIn<Lent<'a, Node>>;
    /// A slice of a lent sliced payload.
    pub type ZbufSlice<'a> = crate::zbuf_slice::ZbufSliceIn<Lent<'a, Node>>;
    /// A locator of a lent message.
    pub type Locator<'a> = crate::locator::LocatorIn<Lent<'a, Node>>;
    /// An extension entry of a lent [`Query`]'s chain.
    #[cfg(feature = "request-query")]
    pub type QueryExtEntry<'a> = crate::query_ext_entry::QueryExtEntryIn<Lent<'a, Node>>;
    /// The body of a lent [`QueryExtEntry`].
    #[cfg(feature = "request-query")]
    pub type QueryExtEntryVariant<'a> =
        crate::query_ext_entry::QueryExtEntryVariantIn<Lent<'a, Node>>;
    /// The ZBuf body of a lent [`QueryExtEntry`].
    #[cfg(feature = "request-query")]
    pub type QueryValueZbuf<'a> = crate::query_value_zbuf::QueryValueZbufIn<Lent<'a, Node>>;
}

// R311dl — single-source-of-truth wire-protocol MID / flag constants.
//
// Each constant is a wire-spec-frozen byte from
// `vendor/zenoh-pico/include/zenoh-pico/protocol/definitions/{transport,network}.h`.
// Prior to R311dl these constants were duplicated across
// `wz-runtime-tokio::session_glue::wire_const` and
// `wz-session-core::network_message::wire_const`; the spec-frozen
// nature of the bytes made the duplication harmless but the DRY
// violation was an authoring smell. wz-codecs is the natural home
// because codec emit/decode is what owns the wire-shape ground truth.
//
// Both consumer modules now `pub use wz_codecs::wire_const::*;` and
// keep their local `wire_const` shim purely as a re-export so callsite
// references (`wire_const::N_MID_PUSH` etc.) stay untouched.
// The zenoh ENCODING id table, here so a `no_std` consumer can name the encoding
// a Put declares. See the module's own header for why a second transcription was not an option.
#[path = "encoding_ids.rs"]
pub mod encoding_ids;

// A table of names a shared library reads in place, with no pointer for its loader to relocate:
// the encoding ids' table above, and the generated tables of names above this crate.
#[path = "packed_names.rs"]
pub mod packed_names;

// The VLE (`zint`) codec of zenoh's serialization format, which both C ABIs export, here for the
// encoding id table's reason (see the module's own header).
#[path = "vle.rs"]
pub mod vle;

pub mod wire_const {
    /// The zenoh protocol version this workspace reads and writes, the
    /// `version` byte an Init, a Join, a Scout and a Hello each carry
    /// (`commons/zenoh-protocol/src/lib.rs` @ `pub const VERSION: u8 = 0x09;`).
    ///
    /// A message announcing another version is laid out by a protocol this
    /// workspace does not implement, so its body after that byte is not one a
    /// reader here can claim to have read. Upstream refuses such an InitSyn
    /// (`io/zenoh-transport/src/unicast/establishment/accept.rs` @
    /// `if init_syn.version != input.mine_version {`) and ignores such a Join
    /// (`io/zenoh-transport/src/multicast/rx.rs` @
    /// `if join.version != self.manager.config.version {`).
    pub const PROTOCOL_VERSION: u8 = 0x09;
    /// Transport-message OAM (`zenoh-protocol/src/transport/mod.rs:54`
    /// `id::OAM`). Ungated with `T_MID_INIT` below and for the same reason:
    /// the bare MID is wire-spec ground truth, and a reader that does not
    /// know 0x00 is a MID cannot tell an operations-and-maintenance message
    /// from an unrecognised one.
    ///
    /// Its body is NOT shaped like the other transport MIDs': header bits
    /// 5..6 carry the body's ENCODING (`common/extension.rs:64-67`
    /// `iext::ENC_*`) where the others carry flags, and the ext chain is
    /// written BEFORE the body rather than after it
    /// (`zenoh-codec/src/transport/oam.rs`, header -> id -> extensions ->
    /// payload).
    pub const T_MID_OAM: u8 = 0x00;
    /// Transport OAM's ENCODING field in its transport-header position:
    /// `iext::ENC_MASK` (`common/extension.rs:67`), bits 5..6, selecting the
    /// body's shape (Unit / Z64 / ZBuf, with 0b11 reserved) where every other
    /// transport MID spends those two bits on flags.
    ///
    /// Ungated with [`T_MID_OAM`] above and for the same reason. Unlike the
    /// `FLAG_T_*` consts below it has no GATED sibling to be checked against,
    /// because no `codec-*` feature decodes an OAM body — the arm that reads
    /// it in `wz_session_core::inbound` carries no feature at all.
    ///
    /// NOT in [`transport_flag_mask`]: that table answers where a lost stream
    /// may RESUME, and `oam_is_a_transport_mid_this_gate_still_refuses` is
    /// where the measured reason 0x00 is kept out of it lives. A decoder that
    /// already knows it is looking at an OAM reads the field with this mask.
    pub const FLAG_T_OAM_ENC: u8 = 0x60;
    /// Transport-message INIT (transport.h:20).
    ///
    /// R311y630 — UNGATED, on R311kx's reasoning for `T_MID_KEEP_ALIVE` below
    /// rather than a new one: the bare MID is wire-spec ground truth, an unused
    /// `pub const` is warning-free, and a SECOND independent axis now consumes
    /// it. That axis is `wz_session_core::ext_admit`, which judges which
    /// extension chains a participant of each transport message may accept —
    /// a question about the wire that does not depend on whether THIS build
    /// can decode that message's body, and a module that must therefore be
    /// unconditional. Gating the id made an unconditional consumer impossible
    /// and was caught by the isolated-crate lanes, not by any workspace build.
    pub const T_MID_INIT: u8 = 0x01;
    /// Transport-message OPEN (transport.h:21). Ungated with `T_MID_INIT`
    /// above and for the same reason.
    pub const T_MID_OPEN: u8 = 0x02;
    /// Transport-message CLOSE (transport.h:22). Ungated with `T_MID_INIT`
    /// above and for the same reason.
    pub const T_MID_CLOSE: u8 = 0x03;
    /// Per-session liveness ping (transport.h:24 MID 0x04). Lease-timer
    /// reset on receive. Ungated since R311kx (was `codec-keep-alive`):
    /// two independent axes consume it — the codec-keep-alive RX parse
    /// arm AND the transport-keepalive TX emitter
    /// (wz-session-core::handshake_encode::encode_keep_alive) — and the
    /// bare MID is wire-spec ground truth like the ungated `T_MID_FRAME`
    /// / `T_MID_FRAGMENT` below; an unused pub const is warning-free.
    pub const T_MID_KEEP_ALIVE: u8 = 0x04;
    /// Established-session payload carrier (transport.h:79 MID 0x05).
    /// Body = VLE sn + tail payload; optional ext chain between sn and
    /// payload when Z flag set.
    pub const T_MID_FRAME: u8 = 0x05;
    /// Reliable channel discriminator for `T_MID_FRAME` (1 = reliable,
    /// 0 = best-effort) per transport.h:80.
    pub const FLAG_T_FRAME_R: u8 = 0x20;

    /// Fragmented established-session payload carrier (transport.h:38 MID
    /// 0x06). Body = VLE sn + tail payload (the same body codec as
    /// `T_MID_FRAME`, `sources/codecs/fragment.scxml`); the per-fragment R
    /// (reliable) and M (more) discriminators live in the transport header
    /// byte, not the body. Header layout `|Z|M|R| FRAGMENT|`
    /// (transport.h:485). Reassembled fragments re-enter the `T_MID_FRAME`
    /// decode path as a complete NetworkMessage batch.
    pub const T_MID_FRAGMENT: u8 = 0x06;
    /// Reliable channel discriminator for `T_MID_FRAGMENT` (1 = reliable,
    /// 0 = best-effort) per transport.h:86 (`_Z_FLAG_T_FRAGMENT_R`, 1<<5).
    /// Part of the reassembly chain key alongside the peer ZID.
    pub const FLAG_T_FRAGMENT_R: u8 = 0x20;
    /// More-fragments discriminator for `T_MID_FRAGMENT` (1 = more
    /// fragments follow, 0 = final fragment) per transport.h:87
    /// (`_Z_FLAG_T_FRAGMENT_M`, 1<<6). The reassembly slot FSM guards
    /// Continue-vs-Final on this bit.
    pub const FLAG_T_FRAGMENT_M: u8 = 0x40;

    /// Multicast transport JOIN message id (`_Z_MID_T_JOIN`, transport.h:39).
    /// JOIN is the handshake-FREE multicast transport's peer-announcement
    /// beacon (the multicast analogue of INIT+OPEN): a peer periodically
    /// multicasts a JOIN carrying its zid + lease so group members learn of
    /// it (session-fsm §3.1/§3.2). Distinct namespace from the scouting
    /// `S_MID_*` ids; the `join` body codec (`sources/codecs/join.scxml`)
    /// omits this header byte, so the multicast glue prepends it (mirror of
    /// the session_glue `T_MID_*` framing).
    pub const T_MID_JOIN: u8 = 0x07;
    /// Size-parameters carrier for `T_MID_JOIN` (sn_res + batch_size
    /// present) per transport.h (`_Z_FLAG_T_JOIN_S`, 1<<6). The `join`
    /// codec gates its optional `sn_res` / `batch_size` fields on this flag
    /// (decode `s & 0x01`); a minimal JOIN (no resolution negotiation)
    /// clears it.
    #[cfg(feature = "codec-join")]
    pub const FLAG_T_JOIN_S: u8 = 0x40;
    /// Lease-unit selector for `T_MID_JOIN` per transport.h:60
    /// (`_Z_FLAG_T_JOIN_T`, 1<<5): 1 = the lease VLE is in SECONDS
    /// (zenoh-pico `_z_t_msg_make_join` sets it for every whole-second
    /// lease, so the default 10000ms rides the wire as 10), 0 =
    /// milliseconds. The `join` body codec carries the raw VLE; the
    /// multicast glue owns the unit projection (encode divides, decode
    /// multiplies — codec/transport.c:59-62 / 161-164).
    #[cfg(feature = "codec-join")]
    pub const FLAG_T_JOIN_T: u8 = 0x20;

    /// InitAck discriminator (0 = InitSyn, 1 = InitAck). UNGATED, on
    /// `T_MID_INIT`'s reasoning above: a link's peer binding
    /// (`wz_session_core::datagram_peer`) asks whether a datagram is an
    /// `InitSyn` of every build that carries a unicast link, whether or not
    /// that build decodes the INIT body.
    pub const FLAG_T_INIT_A: u8 = 0x20;
    /// Size parameters carrier (sn_res + batch_size present). UNGATED, with
    /// `FLAG_T_INIT_A`: a stream link reads past an Init's fields to its
    /// extension chain (`wz_session_core::handshake_sieve`) in every build that
    /// carries one, whether or not that build decodes the INIT body.
    pub const FLAG_T_INIT_S: u8 = 0x40;

    /// OpenAck discriminator (0 = OpenSyn, 1 = OpenAck). UNGATED for the
    /// reason `FLAG_T_INIT_S` is: an OpenSyn's cookie is read past there.
    pub const FLAG_T_OPEN_A: u8 = 0x20;
    /// Lease in seconds (1) vs milliseconds (0).
    #[cfg(feature = "codec-open-body")]
    pub const FLAG_T_OPEN_T: u8 = 0x40;

    /// Session-close vs link-only close.
    #[cfg(feature = "codec-close")]
    pub const FLAG_T_CLOSE_S: u8 = 0x20;

    /// Ext-chain presence bit, shared across every `T_MID_T_*` header
    /// (transport.h:44 `_Z_FLAG_T_Z = 0x80`) AND the two SCOUTING headers.
    ///
    /// R311y607 — the name says `T` and the bit does not: pico spells it
    /// `_Z_MSG_EXT_FLAG_Z` at the ext layer and tests it on a scouting header
    /// with the same value (`_z_scouting_message_decode_na`, message.c:756).
    /// The name is kept rather than split, because one bit with two names is
    /// how a reader ends up believing there are two bits.
    ///
    /// UNGATED: every header that carries a chain reads it through this name,
    /// and a stream link clears it on a handshake message whose last extension
    /// it passes over (`wz_session_core::handshake_sieve`) in every build that
    /// carries one, whatever codecs that build decodes.
    pub const FLAG_T_Z: u8 = 0x80;

    /// REQUEST envelope MID (network.h:36). Gated on `codec-request`.
    #[cfg(feature = "codec-request")]
    pub const N_MID_REQUEST: u8 = 0x1C;
    /// PUSH envelope MID (network.h:35). Pub/sub data carrier.
    #[cfg(feature = "codec-push")]
    pub const N_MID_PUSH: u8 = 0x1D;
    /// RESPONSE_FINAL marker MID (network.h:38).
    #[cfg(feature = "codec-response-final")]
    pub const N_MID_RESPONSE_FINAL: u8 = 0x1A;
    /// OAM envelope MID (network.h:33). Unconditional — the `oam`
    /// codec module is always present in wz-codecs (no codec-oam
    /// feature exists).
    pub const N_MID_OAM: u8 = 0x1F;
    /// Network-MID ext-chain presence bit, shared across every `N_MID_*`
    /// header (network.h `_Z_FLAG_N_Z = 0x80`) — the network-message
    /// sibling of [`FLAG_T_Z`]. Set when a Z-gated extension chain
    /// follows the envelope header (e.g. the OAM qos extension). Bare
    /// `0x80` literals on network headers should reference this.
    pub const FLAG_N_Z: u8 = 0x80;
    /// The `id` a conforming peer computes from an OAM's id field.
    ///
    /// `OamId` is a `u16` in BOTH namespaces — `zenoh-protocol/src/network/
    /// oam.rs:16` and `zenoh-protocol/src/transport/oam.rs:16` each declare
    /// `pub type OamId = u16;` — and both codecs reach it through the plain
    /// `Zenoh080`, whose integer derive is `let x: u64 = self.read(reader)?;
    /// Ok(x as $uint)` (`zenoh-codec/src/core/zint.rs`, `uint_impl!(u16)`).
    /// It TRUNCATES. The codec that refuses an out-of-range zint is
    /// `Zenoh080Bounded<u16>`, a different codec, and neither OAM arm selects
    /// it.
    ///
    /// So the field has TWO widths and they are not the same fact: its WIRE
    /// width is a full zint, and its VALUE width is 16 bits. A reader that
    /// collapses them is wrong whichever way it leans — read narrow and it
    /// refuses messages the network delivers (halting a batch walk on a
    /// message stock zenoh reads to the end), read wide and it reports an id
    /// no peer acts on, including missing `OAM_LINKSTATE_ID` when the low
    /// 16 bits are exactly that. R311y879 measured both directions; before
    /// it, wz held one of each.
    ///
    /// Ungated for the same reason `N_MID_OAM` and `T_MID_OAM` are: neither
    /// OAM decode arm is behind a `codec-*` feature.
    pub const fn oam_id_from_wire(raw: u64) -> u16 {
        zint_as_u16(raw)
    }
    /// Upstream's `uint_impl!(u16)` SHAPE — read the full zint, keep the low 16
    /// bits (`zenoh-codec/src/core/zint.rs`).
    ///
    /// The two accessors around it are FIELD identities and this is the
    /// operation they share, kept separate because they are different facts: a
    /// round that discovers one of those fields is actually
    /// `Zenoh080Bounded<u16>` after all changes that accessor and must not
    /// change the other. Callers that mean a field name a field; this is for
    /// the wire-level readers (`SpanCursor::vle_u16_truncated`, which lives a
    /// crate above and so cannot be linked from here) that read the shape
    /// before they know which field it is.
    pub const fn zint_as_u16(raw: u64) -> u16 {
        raw as u16
    }
    /// The edge weight a conforming peer computes from a `link_weights` element.
    ///
    /// The SECOND field found to hold the wire/value collapse
    /// [`oam_id_from_wire`] names, and the one that leaned the costly way.
    /// `zenoh/src/net/codec/linkstate.rs:125` reads it as `let w: u16 =
    /// codec.read(&mut *reader)?` on the plain `Zenoh080`, so the same
    /// `uint_impl!(u16)` derive applies: read the full ZInt, TRUNCATE. wz
    /// declared the field `uint16` in `sources/codecs/linkstate_weight.scxml`
    /// and SCE derives its read width from the storage type, so the emitted
    /// reader was `read_vle_u16`, which reads the whole ZInt and refuses a
    /// value past `u16::MAX` where upstream keeps its low 16 bits.
    ///
    /// The price was the whole advertisement, not the field.
    /// `walk_linkstate_body` declines on any parse error, so a reader saw the
    /// opaque blob R311y597 had closed; and `try_parse_linkstate_oam` answered
    /// `Malformed`, so wz dropped a topology every conforming peer folded into
    /// its routing table — wz and the network disagreeing about who is
    /// reachable, which is the failure a replacement cannot have.
    ///
    /// Ungated for the same reason its sibling is: the linkstate OAM arm sits
    /// behind no `codec-*` feature.
    pub const fn linkstate_weight_from_wire(raw: u64) -> u16 {
        zint_as_u16(raw)
    }
    /// `oam::id::OAM_LINKSTATE` (zenoh `commons/zenoh-protocol/src/
    /// network/oam.rs:27`) — the OAM message id whose ZBuf body carries a
    /// linkstate-peer topology `LinkStateList`.
    ///
    /// `u16`-typed because that is the width the VALUE has
    /// ([`oam_id_from_wire`]); the generated `Oam.id` field is a VLE `u64`
    /// because that is the width the WIRE has. Compare against a decoded id
    /// by truncating the id, never by widening this constant — the two are
    /// not interchangeable, and calling the wide read "a superset" (as this
    /// doc did until R311y879) is what let an id of `0x1_0001` be reported as
    /// a non-linkstate OAM while every conforming peer walked its body as a
    /// topology advertisement. Gated on `codec-linkstate`.
    #[cfg(feature = "codec-linkstate")]
    pub const OAM_LINKSTATE_ID: u16 = 0x0001;
    /// INTEREST envelope MID (network.h:39). Unconditional — the
    /// `interest` codec module is always present in wz-codecs (no
    /// codec-interest feature exists).
    pub const N_MID_INTEREST: u8 = 0x19;
    /// RESPONSE envelope MID (network.h:37). Gated on `codec-response`.
    #[cfg(feature = "codec-response")]
    pub const N_MID_RESPONSE: u8 = 0x1B;
    /// R311y615 (§4.10) — `N` flag on a NETWORK envelope header
    /// (network.h `_Z_FLAG_N_*_N`, bit 5): the message's wireexpr carries an
    /// inline keyexpr suffix.
    ///
    /// Same bit value as [`FLAG_D_N`] and named separately for the same reason
    /// that one is: the two live in different header namespaces, and a reader
    /// who sees a declaration-body constant on a `Push` header has been told
    /// something false about which table to consult. It exists at all because
    /// every construction site was writing the literal `0x20` — the MID beside
    /// it comes from the codec's generated `Default`, so the flag was the one
    /// byte in the header that no name covered.
    #[cfg(any(
        feature = "codec-push",
        feature = "codec-request",
        feature = "codec-response"
    ))]
    pub const FLAG_N_N: u8 = 0x20;
    /// `T` on a zenoh-message PUT header (`sources/codecs/msg_put.scxml:104`):
    /// a timestamp follows. R311y617 — named for the same reason
    /// [`FLAG_N_N`] was: the three PUT body flags were every fixture's
    /// literals, and a fixture that spells `0x40` when it means "an encoding
    /// follows" is a byte string wearing a struct. The R311y617 payload
    /// sub-decoder's own first fixture set the WRONG one of these three and
    /// the record stopped decoding — which is exactly the failure a name
    /// prevents and a literal invites.
    pub const FLAG_Z_PUT_T: u8 = 0x20;
    /// `E` on a zenoh-message PUT header (`msg_put.scxml:105`): an encoding
    /// follows. See [`FLAG_Z_PUT_T`].
    pub const FLAG_Z_PUT_E: u8 = 0x40;
    /// `Z` on a zenoh-message PUT header (`msg_put.scxml:106`): an extension
    /// chain follows. See [`FLAG_Z_PUT_T`].
    pub const FLAG_Z_PUT_Z: u8 = 0x80;
    /// `E` on a zenoh-message ERR header (`out/wz-codecs/err.rs:94`): an
    /// encoding follows.
    ///
    /// R311y622 (§1.1s) — its own name rather than a reuse of
    /// [`FLAG_Z_PUT_E`], which happens to be the same byte. The two are flags
    /// on DIFFERENT headers, and a fixture that reached for the PUT constant to
    /// set a bit on an ERR would be asserting a coincidence: nothing in either
    /// wire spec ties them, and the day one moves the reuse becomes a silent
    /// misread rather than a compile error.
    #[cfg(feature = "codec-response")]
    pub const FLAG_Z_ERR_E: u8 = 0x40;
    /// `Z` on a zenoh-message ERR header (`sources/codecs/err.scxml:74`): an
    /// extension chain follows.
    ///
    /// R311y639 (§4.30) — added for the same reason [`FLAG_Z_ERR_E`] carries
    /// its own name rather than borrowing the PUT one, and the round that
    /// needed it is the argument: an `Err` declares the shm ext in its own
    /// right (`zenoh-protocol-1.5.0/src/zenoh/err.rs:49-68`,
    /// `zextunit!(0x2, true)`), so a fixture must be able to hang a chain on an
    /// ERR header without spelling a PUT constant at it.
    #[cfg(feature = "codec-response")]
    pub const FLAG_Z_ERR_Z: u8 = 0x80;
    /// DECLARE envelope MID (network.h:34). Gated on `codec-declare`.
    #[cfg(feature = "codec-declare")]
    pub const N_MID_DECLARE: u8 = 0x1E;
    /// `I` flag on the outer DECLARE header (network.h:62 `_Z_DECLARE_ID`):
    /// when set, an `interest_id` VLE follows the header — the DECLARE is a
    /// reply to a pending Interest (R283 liveliness-query reply) rather
    /// than an unsolicited declaration. Gated on `codec-declare`.
    #[cfg(feature = "codec-declare")]
    pub const FLAG_N_DECLARE_I: u8 = 0x20;

    // ─── inner declaration-body MIDs (declarations.h:30-39) ───
    //
    // The body kind of a DECLARE(0x1E) message. Disjoint sub-namespace
    // from the outer T_/N_/S_ MIDs — disambiguated by being read after the
    // DECLARE envelope header. Centralised here so every `build_declare_*`
    // / `build_undeclare_*` constructor (and the R283 interest-response
    // builder in wz-session-core::declare::local_token) references one
    // source instead of a per-site literal.
    /// `_Z_DECL_KEXPR_MID` — declare a keyexpr-id mapping.
    #[cfg(feature = "codec-declare")]
    pub const D_MID_KEXPR: u8 = 0x00;
    /// `_Z_UNDECL_KEXPR_MID` — retract a keyexpr-id mapping.
    #[cfg(feature = "codec-declare")]
    pub const D_MID_UNDECL_KEXPR: u8 = 0x01;
    /// `_Z_DECL_SUBSCRIBER_MID`.
    #[cfg(feature = "codec-declare")]
    pub const D_MID_SUBSCRIBER: u8 = 0x02;
    /// `_Z_UNDECL_SUBSCRIBER_MID`.
    #[cfg(feature = "codec-declare")]
    pub const D_MID_UNDECL_SUBSCRIBER: u8 = 0x03;
    /// `_Z_DECL_QUERYABLE_MID`.
    #[cfg(feature = "codec-declare")]
    pub const D_MID_QUERYABLE: u8 = 0x04;
    /// `_Z_UNDECL_QUERYABLE_MID`.
    #[cfg(feature = "codec-declare")]
    pub const D_MID_UNDECL_QUERYABLE: u8 = 0x05;
    /// `_Z_DECL_TOKEN_MID`.
    #[cfg(feature = "codec-declare")]
    pub const D_MID_TOKEN: u8 = 0x06;
    /// `_Z_UNDECL_TOKEN_MID`.
    #[cfg(feature = "codec-declare")]
    pub const D_MID_UNDECL_TOKEN: u8 = 0x07;
    /// `_Z_DECL_FINAL_MID` (declarations.c:131) — single-byte terminator
    /// of an Interest-driven declaration batch.
    #[cfg(feature = "codec-declare")]
    pub const D_MID_FINAL: u8 = 0x1A;
    /// `N` flag on a declaration-body header (declarations.h) — an inline
    /// keyexpr suffix follows. Same bit value as several other `*_N`
    /// flags but named per its declaration-body context.
    #[cfg(feature = "codec-declare")]
    pub const FLAG_D_N: u8 = 0x20;

    /// Scouting-message SCOUT MID (transport.h:28 `_Z_MID_SCOUT`). The
    /// scouting MID namespace is disjoint from the transport (`T_MID_*`)
    /// and network (`N_MID_*`) namespaces: scouting frames travel on the
    /// pre-session multicast link, transport/network frames on the
    /// session link, so the byte value 0x01 is context-disambiguated by
    /// which link decoded it (no collision with `T_MID_INIT`). The
    /// scout/hello body codecs carry no header byte (`_z_scout_encode`
    /// ignores it); the scouting-message envelope prepends this MID —
    /// the wz glue prepends it the same way session_glue prepends
    /// `T_MID_INIT`.
    ///
    /// R311y630d — UNGATED, with `T_MID_INIT` and for the same reason: the
    /// bare MID is wire-spec ground truth and `wz_session_core::ext_admit` is
    /// an unconditional consumer. It is also the id whose ambiguity that
    /// module now makes structural — the note above says `0x01` is
    /// "context-disambiguated by which link decoded it", and
    /// `ExtCarrier::Scouting` is that context turned into a type rather than
    /// left as a convention a caller has to remember.
    pub const S_MID_SCOUT: u8 = 0x01;
    /// Scouting-message HELLO MID (transport.h:29 `_Z_MID_HELLO`). See
    /// [`S_MID_SCOUT`] for the disjoint-namespace rationale, and for why it
    /// is ungated.
    pub const S_MID_HELLO: u8 = 0x02;
    /// Scouting HELLO locators-present flag (`_Z_FLAG_T_HELLO_L`, bit 5).
    /// Set on the HELLO header byte when the Hello body carries a
    /// locator list; the `hello` body codec projects it to its
    /// single-bit `l` flag-input via `(header >> 5) & 1`. Gated on
    /// `codec-hello`.
    #[cfg(feature = "codec-hello")]
    pub const FLAG_S_HELLO_L: u8 = 0x20;

    /// R311y609 — the TRANSPORT HEADER SPACE: which MIDs the transport wire
    /// format defines, and which flag bits each of them may legally carry
    /// (the shared `Z` bit included). `None` = no transport message has this
    /// MID at all.
    ///
    /// # Why this one is UNGATED
    ///
    /// Same ground as [`T_MID_FRAME`] and [`T_MID_KEEP_ALIVE`]: it is
    /// wire-spec ground truth. Its consumer — a passive observer asking "could
    /// this byte have been produced by a zenoh transport header"
    /// (`wz-session-core::passive`, stream resynchronisation) — is asking
    /// about the WIRE, not about which codecs the reading build compiled. A
    /// gated answer would call a message the build merely cannot DECODE "not a
    /// transport header", which is the R311y605 Unknown-JOIN defect one layer
    /// down: a feature-poor observer would resynchronise onto a different
    /// boundary than a feature-rich one over the same bytes.
    ///
    /// The literals below are the same bytes the gated `T_MID_*` / `FLAG_T_*`
    /// consts above spell. Two spellings on purpose, and
    /// `transport_header_space_agrees_with_the_gated_consts` (an all-features
    /// test) is what keeps them equal — the alternative, ungating eleven
    /// consts, would move a feature boundary the codec census gates measure.
    pub const fn transport_flag_mask(mid: u8) -> Option<u8> {
        // The ext-chain bit rides every transport header (`FLAG_T_Z`).
        const Z: u8 = 0x80;
        // OAM (`0x00`) is DELIBERATELY ABSENT, and it is the one MID in the
        // transport space that is. See
        // `oam_is_a_transport_mid_this_gate_still_refuses` below: this
        // predicate answers "may a stream reader RESUME here", not "is this a
        // transport MID", and admitting 0x00 was measured to cost the resync
        // scan a third of what it recovers.
        match mid {
            0x01 => Some(Z | 0x20 | 0x40), // INIT: A | S
            0x02 => Some(Z | 0x20 | 0x40), // OPEN: A | T
            0x03 => Some(Z | 0x20),        // CLOSE: S
            0x04 => Some(Z),               // KEEP_ALIVE: no flags of its own
            0x05 => Some(Z | 0x20),        // FRAME: R
            0x06 => Some(Z | 0x20 | 0x40), // FRAGMENT: R | M
            0x07 => Some(Z | 0x20 | 0x40), // JOIN: T | S
            _ => None,
        }
    }

    /// R311y609 — could `header` be the first byte of a transport message?
    ///
    /// True for 42 of the 256 byte values (`transport_header_space_is_42_of_256`
    /// counts them), which is what makes a chain of these a usable
    /// resynchronisation signal: the MID must be one of seven, AND every flag
    /// bit it sets must be one that MID defines.
    ///
    /// A byte failing either test is one a stream reader will not RESUME on.
    /// That is a NARROWER claim than "no conforming sender wrote it", and the
    /// difference has a name: `T_MID_OAM` (0x00) is a conforming header this
    /// predicate refuses anyway. See
    /// `oam_is_a_transport_mid_this_gate_still_refuses`.
    ///
    /// Says nothing about the BODY — a credible header with a corrupt body is
    /// still a decode error, reported as one.
    pub const fn is_credible_transport_header(header: u8) -> bool {
        match transport_flag_mask(header & 0x1F) {
            Some(defined) => header & 0xE0 & !defined == 0,
            None => false,
        }
    }

    /// R2803 — may a framing unit on a LOWLATENCY link begin with this byte?
    ///
    /// A lowlatency link does not carry the universal message set. Upstream's
    /// `TransportBodyLowLatency` is `Close | KeepAlive | Network(NetworkMessage)`
    /// (`commons/zenoh-protocol/src/transport/mod.rs` @ `pub enum TransportBodyLowLatency {`),
    /// so its DATA-carrying frames are network messages with no `Frame` wrapper
    /// and no sequence number. Every one of them fails
    /// [`is_credible_transport_header`], because a network MID is `0x19..=0x1F`
    /// and no transport MID is — the two spaces do not overlap, which is what
    /// makes one predicate able to admit both without becoming ambiguous.
    ///
    /// Measured cost of not having this: a real lowlatency capture desynchronised
    /// on its FIRST data frame (`ImplausibleHeader { header: 0x9e }`, a Declare)
    /// and every later byte of a 20 KiB stream was abandoned, while the handshake
    /// before it read cleanly.
    ///
    /// ⚠ DELIBERATELY WEAKER ON THE FLAG BITS than its transport sibling, on
    /// that predicate's own argument: strictness is the right test for a SCAN
    /// over bytes whose framing is unknown, and the wrong one at a boundary the
    /// reader is already synchronised to. This is asked only just past a length
    /// prefix already read, so the question is "is this a MID this link may
    /// carry", not "is every flag bit defined". A network header with undefined
    /// flags reaches the decoder and is reported there, which is the direction
    /// this project prefers: confidently wrong beats silent.
    pub const fn is_credible_lowlatency_header(header: u8) -> bool {
        if is_credible_transport_header(header) {
            return true;
        }
        // THE SPACE, not this build's subset of it, and the difference is
        // load-bearing twice over.
        //
        // ⛔ The `N_MID_*` constants are FEATURE-GATED — `N_MID_DECLARE` is
        // behind `codec-declare`. Naming them in a `matches!` pattern compiles
        // only where every one of them exists; where one does not, the bare
        // path stops being a constant and becomes a BINDING that matches
        // everything. `feature_gate_diagnostic` caught exactly that, on a
        // build this round never ran by hand.
        //
        // ⚠ And the semantic answer is the same one: this predicate asks
        // "which MID space is this byte in", which is a fact about the WIRE.
        // "Does this build decode a Declare" is a different question, and
        // answering it here would make a build without `codec-declare` call a
        // real Declare implausible and desynchronise — the very defect this
        // function exists to repair.
        //
        // The range is closed and contiguous upstream, where the block's own
        // comment says the remaining ids are the transport space's:
        // `commons/zenoh-protocol/src/network/mod.rs` @ `pub const INTEREST: u8 = 0x19;`
        const NETWORK_MID_FIRST: u8 = 0x19; // INTEREST
        const NETWORK_MID_LAST: u8 = 0x1F; // OAM
        let mid = header & 0x1F;
        mid >= NETWORK_MID_FIRST && mid <= NETWORK_MID_LAST
    }

    /// R311y611 — the flag bits `header` sets that its own MID does not define,
    /// or `None` when the MID is not a transport MID at all.
    ///
    /// THE WEAKER QUESTION, and a reader needs both. `is_credible_transport_header`
    /// above answers "could a conforming sender have written this byte", which
    /// is the right test for a SCAN over bytes whose framing is unknown:
    /// strictness is free there, and it is what makes a chain of these
    /// discriminating.
    ///
    /// It is the wrong test at a boundary the reader is already synchronised
    /// to. Fourteen byte values — every known MID with a reserved bit set — are
    /// refused by it and NAMED by `parse_inbound`, which dispatches on
    /// `header & 0x1F` and ignores the reserved bits exactly as zenoh's own
    /// decoder does. Treating one of those as loss of framing makes a reader
    /// skip real data over a bit nobody has defined yet, which is the failure
    /// this project ranks worst: confidently wrong beats silent.
    ///
    /// So: `None` is "this cannot be a transport message", and `Some(bits)`
    /// with `bits != 0` is "a transport message from a sender whose wire-spec
    /// vintage is not this one" — a divergence to REPORT, not to refuse.
    pub const fn reserved_transport_flags(header: u8) -> Option<u8> {
        match transport_flag_mask(header & 0x1F) {
            Some(defined) => Some(header & 0xE0 & !defined),
            None => None,
        }
    }

    /// May a sender of this wire write `byte` as the first byte of a batch:
    /// the first byte of a datagram the link delimits, or the first byte past
    /// a stream unit's length prefix?
    ///
    /// A question about the message ID alone (the low five bits), asked of
    /// every sender of the wire and every configuration of it, so it is wider
    /// than the credibility tests above, which ask what may begin a unit on a
    /// link whose configuration the reader holds:
    ///
    /// - a transport message's header, whose ID is one of the eight,
    ///   `T_MID_OAM` to `T_MID_JOIN`;
    /// - a batch header, whose only value bit is bit 0
    ///   (`io/zenoh-transport/src/common/batch.rs` @
    ///   `const COMPRESSION: u8 = 1; // 1 << 0`), so its ID reads `0x00` or
    ///   `0x01`;
    /// - on a lowlatency link, a network message's header, written with no
    ///   frame around it (`io/zenoh-transport/src/unicast/lowlatency/link.rs`
    ///   @ `pub(crate) async fn send_with_link(`), whose ID is one of
    ///   `N_MID_INTEREST` to `N_MID_OAM`.
    ///
    /// The IDs `0x08` to `0x18` are in neither space, so a front that reads
    /// one is not a byte such a sender wrote.
    pub const fn is_wire_front(byte: u8) -> bool {
        let id = byte & 0x1F;
        id <= T_MID_JOIN || (id >= N_MID_INTEREST && id <= N_MID_OAM)
    }
}

/// R311y609 — the ungated transport header space, checked against the gated
/// consts that spell the same bytes. The whole point of the duplication is
/// that a feature-poor build still knows the shape of the wire; the whole
/// point of this test is that it knows the RIGHT shape.
#[cfg(test)]
mod transport_header_space {
    use super::wire_const::*;

    /// Every gated `T_MID_*` const, with the flag bits its own gated
    /// `FLAG_T_*` consts define. Compiles only with the features on, which is
    /// exactly the build that can state the claim.
    #[test]
    #[cfg(all(
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "codec-close",
        feature = "codec-frame",
        feature = "codec-join"
    ))]
    fn transport_header_space_agrees_with_the_gated_consts() {
        let expect: [(u8, u8); 7] = [
            (T_MID_INIT, FLAG_T_Z | FLAG_T_INIT_A | FLAG_T_INIT_S),
            (T_MID_OPEN, FLAG_T_Z | FLAG_T_OPEN_A | FLAG_T_OPEN_T),
            (T_MID_CLOSE, FLAG_T_Z | FLAG_T_CLOSE_S),
            (T_MID_KEEP_ALIVE, FLAG_T_Z),
            (T_MID_FRAME, FLAG_T_Z | FLAG_T_FRAME_R),
            (
                T_MID_FRAGMENT,
                FLAG_T_Z | FLAG_T_FRAGMENT_R | FLAG_T_FRAGMENT_M,
            ),
            (T_MID_JOIN, FLAG_T_Z | FLAG_T_JOIN_T | FLAG_T_JOIN_S),
        ];
        for (mid, flags) in expect {
            assert_eq!(
                transport_flag_mask(mid),
                Some(flags),
                "MID {mid:#04x}: the ungated table and the gated consts disagree"
            );
        }
        // ...and nothing ELSE the gate admits. The 5-bit field holds 32
        // values; the seven above are what a stream reader may RESUME on.
        // `T_MID_OAM` (0x00) is a transport MID this table deliberately omits
        // — `oam_is_a_transport_mid_this_gate_still_refuses` states the price
        // that bought the omission.
        for mid in 0u8..32 {
            let named = expect.iter().any(|(m, _)| *m == mid);
            assert_eq!(
                transport_flag_mask(mid).is_some(),
                named,
                "MID {mid:#04x}: membership of the transport space"
            );
        }
    }

    /// The discrimination this table is bought for, COUNTED rather than
    /// asserted in prose: a resynchronisation scan that accepts any byte as a
    /// header has no signal at all, and one that accepts 42/256 per frame has
    /// `(42/256)^depth`. The number belongs in a test because the depth
    /// default is chosen from it.
    #[test]
    fn transport_header_space_is_42_of_256() {
        let credible = (0u8..=255)
            .filter(|b| is_credible_transport_header(*b))
            .count();
        assert_eq!(
            credible, 42,
            "8 INIT + 8 OPEN + 4 CLOSE + 2 KEEP_ALIVE + 4 FRAME + 8 FRAGMENT + 8 JOIN"
        );
    }

    /// A batch's first byte is one of fifteen IDs whatever its flags: the eight
    /// transport IDs and the seven network IDs a lowlatency link writes bare.
    /// Every header the stream reader resumes on, on either kind of link, and
    /// every batch header, is among them.
    #[test]
    fn a_wire_front_is_one_of_fifteen_ids() {
        let fronts = (0u8..=255).filter(|b| is_wire_front(*b)).count();
        assert_eq!(fronts, 15 * 8);
        for b in 0u8..=255 {
            if is_credible_lowlatency_header(b) || b & !0x01 == 0 {
                assert!(is_wire_front(b), "{b:#04x}");
            }
        }
        assert!(!is_wire_front(0x08) && !is_wire_front(0x18) && !is_wire_front(0xF0));
        // A scan's reading of a front on a link it holds no configuration of
        // (`is_credible_lowlatency_header`) is the transport and network headers.
        let credible = (0u8..=255)
            .filter(|b| is_credible_lowlatency_header(*b))
            .count();
        assert_eq!(credible, 42 + 7 * 8, "transport and network headers");
    }

    /// A MID outside the space is rejected whatever its flags, and a MID
    /// inside it is rejected when it sets a bit it does not define. Both arms
    /// matter: dropping the second would accept 7/32 = 56 of 256 bytes.
    #[test]
    fn an_undefined_flag_bit_is_not_a_credible_header() {
        // KEEP_ALIVE (0x04) defines no flag but Z.
        assert!(is_credible_transport_header(0x04));
        assert!(is_credible_transport_header(0x84));
        assert!(!is_credible_transport_header(0x24));
        assert!(!is_credible_transport_header(0x44));
        // 0x00 and 0x08..=0x1F are refused. 0x00 IS a transport MID and is
        // refused deliberately — `oam_is_a_transport_mid_this_gate_still_refuses`
        // is where that decision and its measured price live.
        assert!(!is_credible_transport_header(0x00));
        for mid in 0x08u8..=0x1F {
            assert!(!is_credible_transport_header(mid), "MID {mid:#04x}");
        }
    }

    /// OAM (`id::OAM = 0x00`, `zenoh-protocol/src/transport/mod.rs:54`) IS a
    /// transport MID — `parse_inbound` decodes it and
    /// `zenoh-codec/src/transport/mod.rs:131` dispatches it — and this gate
    /// refuses it anyway. The refusal is a DECISION with a measured price, not
    /// the omission it looks like, and this test is where the price is written
    /// down.
    ///
    /// # What the gate is actually asked
    ///
    /// Not "is this a transport MID" but "may a stream reader RESUME a message
    /// here". `0x00` is the weakest possible evidence for that: it is the most
    /// common byte in padding, in zeroed buffers and in every truncated
    /// length field, and its two encoding bits admit all four settings (they
    /// are `iext::ENC_*`, `common/extension.rs:64-67`, not flags), so
    /// admitting the MID admits EIGHT byte values including `0x00` itself.
    ///
    /// # The price, measured
    ///
    /// Admitting it was tried and run through
    /// `passive::tests::the_resync_scan_lands_on_the_true_boundary_across_noise`,
    /// whose corpus is seeded and therefore comparable run to run. At the
    /// default resync depth the worst trial's recovered fraction fell from
    /// 55% to 39% at 512 bytes of noise and from 42% to 0% at 8192, and the
    /// lead-in — frames reported before the framing rejoins the truth — grew
    /// from 5 to 14 at 65536. A reader that recovers nothing is worse at
    /// reading OAMs than one that will not resume on their header.
    ///
    /// # The OTHER price, measured at Round 2037 (open-debt item 330)
    ///
    /// Everything above is what ADMITTING the MID costs. What REFUSING it
    /// costs — how often a reader must resume framing on a transport OAM —
    /// went uncounted for the life of this decision, and item 330 was filed
    /// against exactly that gap.
    ///
    /// Counted by reading upstream rather than recalling it, first at zenoh
    /// 1.5.0 and again at the 1.10.2 pin with the same result:
    /// `TransportBody::OAM` is constructed nowhere in the tree except
    /// `TransportBody::rand`'s generator
    /// (`commons/zenoh-protocol/src/transport/mod.rs` @ `8 => TransportBody::OAM(Oam::rand()),`)
    /// and the codec's own decode and fuzz samples. The two live OAM senders —
    /// the link-state network (`zenoh/src/net/protocol/network.rs`
    /// @ `Ok(NetworkBody::OAM(Oam {`) and gossip
    /// (`zenoh/src/net/protocol/gossip.rs` @ `Ok(NetworkBody::OAM(Oam {`) —
    /// both build `NetworkBody::OAM`, which is the NETWORK OAM and rides inside
    /// a Frame. So a peer of either vintage puts no transport OAM on the wire
    /// at all, and the frequency this refusal costs is zero against that
    /// traffic.
    ///
    /// ⚠ NOTHING IN THIS WORKSPACE GATES THAT, and the reason is the same one
    /// `wz_session_core::ext_name::DECLARED_EMPTY` states: upstream is a
    /// REFERENCE and not a dependency here, so a check that read it would be
    /// green on one machine and unrunnable on the next. The anchors above
    /// hold the senders that were found, not the absence of others; the pins
    /// the count was taken at are written here so it can be retaken rather
    /// than trusted.
    /// If a later vintage gains a transport-OAM sender, this half of the
    /// decision is what changes.
    ///
    /// # What is NOT given up
    ///
    /// The decoder's reach. `parse_inbound` names an OAM and reports its
    /// LENGTH, so a batch walk steps over one and reaches what follows it;
    /// this gate only declines to restart a LOST stream on one. That
    /// asymmetry is the same one
    /// `the_header_gate_and_the_decoder_disagree_on_reserved_bits_and_on_oam`
    /// already documents for reserved bits, with a second reason.
    ///
    /// ⚠ Round 2037 — and that compensation is asserted by
    /// `passive::tests::a_transport_oam_is_measured_so_the_batch_walk_reaches_what_follows_it`
    /// and its `an_oam_id_wider_than_u16_...` sibling, which until this round
    /// NO LANE RAN. They sit behind `codec-keep-alive`, which `dissect` pulls
    /// in and which no `cargo test -p wz-session-core` invocation in
    /// `run-ci.sh` selected without a filter that excluded them, so C1bf's
    /// clippy compiled them and nothing executed them. Layer C1af runs them
    /// now. The half of this decision that makes the refusal survivable was
    /// resting on a green suite nobody was running.
    #[test]
    fn oam_is_a_transport_mid_this_gate_still_refuses() {
        assert_eq!(
            transport_flag_mask(T_MID_OAM),
            None,
            "the omission is deliberate; read this test's doc before closing it"
        );
        // The Z bit spelled as the ungated table spells it: `FLAG_T_Z` is
        // itself gated, and this test states a property a feature-poor build
        // must still hold.
        const Z: u8 = 0x80;
        for enc in 0u8..4 {
            let header = T_MID_OAM | (enc << 5);
            assert!(!is_credible_transport_header(header), "{header:#04x}");
            assert!(!is_credible_transport_header(header | Z), "{header:#04x}");
        }
        // And the bits a conforming OAM sets are exactly the ones
        // `FLAG_T_OAM_ENC` names, which is what a reader that DOES know the
        // MID uses to read the body — kept here so the constant has a witness
        // even though the gate above refuses the header.
        assert_eq!(FLAG_T_OAM_ENC, 0x60);
        assert_eq!(reserved_transport_flags(T_MID_OAM), None);
    }
}

#[cfg(test)]
mod ext_envelope_oracle {
    //! R67b: SCXML-comment oracle pinned as cargo test.
    //!
    //! Oracle wire (8 bytes) from sources/codecs/ext_envelope.scxml
    //! line 41-52: 0x01 0x80 0xB1 0x2A 0x52 0x02 0xAB 0xCD.
    //! Layer 3 wire-interop vs zenoh-pico `_z_msg_ext_vec_encode`
    //! is R68 carry (FFI bridge wiring complexity).
    use crate::ext_entry::ExtEntryVariantIn;
    use crate::lent::ExtEnvelope;
    use sce_forge_runtime::codec::SceCursor;

    const ORACLE_WIRE: [u8; 8] = [0x01, 0x80, 0xB1, 0x2A, 0x52, 0x02, 0xAB, 0xCD];

    #[test]
    fn decode_oracle_matches_scxml_comment() {
        let mut cursor = SceCursor::new(&ORACLE_WIRE);
        let env = ExtEnvelope::decode(&mut cursor).expect("decode oracle wire");
        assert_eq!(env.header_flags, 0x01);
        assert_eq!(env.extensions.len(), 3);
        assert_eq!(env.extensions[0].header, 0x80);
        assert_eq!(env.extensions[1].header, 0xB1);
        assert_eq!(env.extensions[2].header, 0x52);
        assert!(matches!(
            env.extensions[0].body,
            ExtEntryVariantIn::CodecZenohExtUnit(_)
        ));
        assert!(matches!(
            env.extensions[1].body,
            ExtEntryVariantIn::CodecZenohExtZint(_)
        ));
        assert!(matches!(
            env.extensions[2].body,
            ExtEntryVariantIn::CodecZenohExtZbuf(_)
        ));
    }

    #[test]
    fn round_trip_oracle_byte_equivalent() {
        let mut cursor = SceCursor::new(&ORACLE_WIRE);
        let env = ExtEnvelope::decode(&mut cursor).expect("decode oracle wire");
        let wire = env.encode_to_vec();
        assert_eq!(
            wire, ORACLE_WIRE,
            "encode(decode(oracle)) must round-trip byte-equivalent"
        );
    }
}

#[cfg(all(
    test,
    feature = "codec-push",
    feature = "codec-declare",
    feature = "codec-request",
    feature = "codec-response",
    feature = "codec-response-final"
))]
mod network_message_records {
    //! A Frame's payload read as the records `network_message.scxml` names.
    use crate::network_message::{NetworkMessageRecord, NetworkMessageRecords};
    use crate::wire_const::*;
    use sce_forge_runtime::codec::CodecError;

    /// One message of each kind, each the shortest its document allows.
    const MESSAGES: [(u8, &[u8]); 7] = [
        (N_MID_INTEREST, &[0x19, 0x03]),
        (N_MID_RESPONSE_FINAL, &[0x1A, 0x05]),
        (N_MID_RESPONSE, &[0x1B, 0x05, 0x01, 0x04, 0x01, 0x00]),
        (N_MID_REQUEST, &[0x1C, 0x05, 0x01, 0x03]),
        (N_MID_PUSH, &[0x1D, 0x01, 0x01, 0x01, 0x61]),
        (N_MID_DECLARE, &[0x1E, 0x1A]),
        (N_MID_OAM, &[0x1F, 0x02]),
    ];

    /// The kind a record was handed out as, by the id its constant names.
    fn kind(record: &NetworkMessageRecord<'_, '_>) -> u8 {
        match record {
            NetworkMessageRecord::CodecZenohInterest(_) => N_MID_INTEREST,
            NetworkMessageRecord::CodecZenohResponseFinal(_) => N_MID_RESPONSE_FINAL,
            NetworkMessageRecord::CodecZenohResponse(_) => N_MID_RESPONSE,
            NetworkMessageRecord::CodecZenohRequest(_) => N_MID_REQUEST,
            NetworkMessageRecord::CodecZenohPush(_) => N_MID_PUSH,
            NetworkMessageRecord::CodecZenohDeclare(_) => N_MID_DECLARE,
            NetworkMessageRecord::CodecZenohOam(_) => N_MID_OAM,
        }
    }

    /// Each kind is handed out by its own id and passed by its own layout when it is not read, and
    /// a transport id ends the sequence before it with no refusal. Turned red by an arm of
    /// `network_message.scxml` with another kind's id, and by its default arm taking the id.
    #[test]
    fn each_kind_is_handed_out_by_its_id_and_a_transport_id_ends_the_records_before_it() {
        let mut payload: std::vec::Vec<u8> = MESSAGES
            .iter()
            .flat_map(|(_, wire)| wire.iter().copied())
            .collect();
        let end = payload.len();
        payload.push(T_MID_KEEP_ALIVE);

        let mut records = NetworkMessageRecords::new(&payload);
        let mut at = 0;
        for (mid, wire) in MESSAGES {
            assert_eq!(records.next().as_ref().map(kind), Some(mid));
            at += wire.len();
            // The next head passes the record, so only a later read tells where it ended.
            let mut upto = NetworkMessageRecords::new(&payload[..at]);
            while upto.next().is_some() {}
            assert_eq!((upto.consumed(), upto.verdict()), (at, Ok(())));
        }
        assert!(records.next().is_none());
        assert_eq!((records.consumed(), records.verdict()), (end, Ok(())));
    }

    /// A record cut short refuses the sequence where it begins, read or passed by.
    #[test]
    fn a_record_cut_short_refuses_the_records_where_it_begins() {
        let payload = [0x1A, 0x05, 0x1D, 0x01, 0x01, 0x05, 0x61];
        let mut records = NetworkMessageRecords::new(&payload);
        assert_eq!(
            records.next().as_ref().map(kind),
            Some(N_MID_RESPONSE_FINAL)
        );
        assert_eq!(records.next().as_ref().map(kind), Some(N_MID_PUSH));
        assert!(records.next().is_none());
        assert_eq!(records.consumed(), 2);
        assert_eq!(records.verdict(), Err(CodecError::NeedMoreBytes));
    }
}

/// Every vector sidecar `xtask regen` writes into `out/wz-codecs` is compiled into its
/// codec's module (`document_vectors` above), and runs as many rows as its document states.
/// A sidecar no module includes would be vectors nothing runs, and a sidecar with fewer
/// tests than the document's `<sce:test-vector>` elements would be a pass over rows that
/// never ran; both fail here. The tests themselves run with the `alloc` feature, which the
/// default features carry.
#[cfg(test)]
mod document_vector_coverage {
    use std::format;
    #[test]
    fn every_vector_sidecar_is_compiled_and_runs_what_its_document_states() {
        let lib = include_str!("lib.rs");
        let out = wz_codegen_build::data_dir("out/wz-codecs");
        let documents = wz_codegen_build::data_dir("sources/codecs");
        let mut sidecars = 0usize;
        for entry in std::fs::read_dir(&out).expect("out/wz-codecs is readable") {
            let name = entry.expect("a directory entry").file_name();
            let name = name.to_string_lossy();
            let Some(stem) = name.strip_suffix("_test.rs") else {
                continue;
            };
            sidecars += 1;
            assert!(
                lib.contains(&format!("\"/../../out/wz-codecs/{stem}_test.rs\"")),
                "out/wz-codecs/{name} is compiled into no module of lib.rs"
            );
            let sidecar = std::fs::read_to_string(out.join(&*name)).expect("the sidecar reads");
            let document = std::fs::read_to_string(documents.join(format!("{stem}.scxml")))
                .expect("the sidecar's document reads");
            assert_eq!(
                sidecar.matches("#[test]").count(),
                document.matches("<sce:test-vector").count(),
                "out/wz-codecs/{name} runs another number of rows than sources/codecs/{stem}.scxml states"
            );
        }
        assert!(sidecars > 0, "out/wz-codecs holds no vector sidecar");
    }
}

/// A Request in a build that reads no Query body (`request-query` off): the Query arm, and the
/// catch-all whose body is a Query, are read past by their framing and held as their tag and their
/// bytes (SCE docs/adr/0072, amendment of 2026-12-15).
#[cfg(all(
    test,
    feature = "alloc",
    feature = "request-put-del",
    not(feature = "request-query")
))]
mod crossed_query {
    use crate::request::{RequestOwned, RequestOwnedVariant, RequestView, RequestViewVariant};
    use crate::Heap;
    use alloc::vec::Vec;
    use sce_forge_runtime::codec::SceCursor;

    /// The head of a Request: its header (mid 0x1C, M set: the key is the sender's alias, with no
    /// suffix), its id 7 and its key's id 5.
    const HEAD: [u8; 3] = [0x5C, 0x07, 0x05];

    /// A Query body: its header (tag 0x03, P and Z set), parameters of two bytes, then two
    /// extension entries, a ZInt one whose Z says another follows and a ZBuf one of two bytes.
    const QUERY: [u8; 10] = [0xC3, 0x02, 0x61, 0x62, 0xB1, 0x2A, 0x52, 0x02, 0xAB, 0xCD];

    /// A body of a tag no arm names (0x05, with C set and its byte), which the codec reads as a
    /// Query's.
    const OTHER: [u8; 2] = [0x25, 0x07];

    /// A Put body: its header (tag 0x01) and a payload of two bytes.
    const PUT: [u8; 4] = [0x01, 0x02, 0xAA, 0xBB];

    fn request(body: &[u8]) -> Vec<u8> {
        HEAD.iter().chain(body).copied().collect()
    }

    /// Each crossed body decodes, owned and as its view, into the alternative that holds the
    /// tag its frame names and its bytes, and the Request writes back byte for byte. Turned red
    /// by a build that reads the Query here, or a crossing that reads its body past or short.
    #[test]
    fn a_crossed_query_is_held_as_its_bytes_and_written_back_unchanged() {
        for (body, tag) in [(&QUERY[..], 0x03), (&OTHER[..], 0x05)] {
            let frame = request(body);
            let mut cursor = SceCursor::new(&frame);
            let owned = RequestOwned::<Heap>::decode(&mut cursor).expect("the Request decodes");
            assert_eq!(cursor.remaining(), 0, "{frame:02X?} is read whole");
            match &owned.body {
                RequestOwnedVariant::Crossed(crossed) => {
                    assert_eq!(crossed.tag(), tag);
                    assert_eq!(crossed.bytes(), body);
                }
                other => panic!("tag {tag:#04x} is crossed; got {other:?}"),
            }
            assert_eq!(owned.encode_to_vec(), frame);
            let view = RequestView::decode(&mut SceCursor::new(&frame)).expect("the view decodes");
            match &view.body {
                RequestViewVariant::Crossed(crossed) => {
                    assert_eq!(crossed.tag(), tag);
                    assert_eq!(crossed.body().as_slice(), body);
                }
                other => panic!("tag {tag:#04x} is crossed; got {other:?}"),
            }
            assert_eq!(view.encode_to_vec(), frame);
        }
    }

    /// A batch of a Request whose Query is crossed and a Request whose body is a Put reads the
    /// Put whole after it. Turned red by a crossing that stops short of the Query's chain.
    #[test]
    fn a_put_after_a_crossed_query_is_read_whole() {
        let batch: Vec<u8> = request(&QUERY).into_iter().chain(request(&PUT)).collect();
        let mut cursor = SceCursor::new(&batch);
        let first = RequestView::decode(&mut cursor).expect("the first Request decodes");
        assert!(matches!(first.body, RequestViewVariant::Crossed(_)));
        let second = RequestView::decode(&mut cursor).expect("the second Request decodes");
        assert!(
            matches!(second.body, RequestViewVariant::CodecZenohMsgPut(_)),
            "the second body is the Put; got {:?}",
            second.body
        );
        assert_eq!(second.encode_to_vec(), request(&PUT));
        assert_eq!(cursor.remaining(), 0);
    }

    /// The body a Request starts at holds the least frame of a Query, which is written as its one
    /// header byte. Turned red by a default that is no Query's frame.
    #[test]
    fn a_default_request_body_writes_the_least_query_frame() {
        match RequestOwnedVariant::<Heap>::default() {
            RequestOwnedVariant::Crossed(crossed) => {
                assert_eq!(crossed.tag(), 0x03);
                assert_eq!(crossed.bytes(), &[0x03]);
            }
            other => panic!("the default body is a crossed Query; got {other:?}"),
        }
    }
}
