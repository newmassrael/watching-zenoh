// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Declare-envelope `ext_qos` — the QoS class zenoh stamps on the Declare
//! network message, and the SSOT for the one extension every
//! Declare envelope a `stamped` session writes carries.
//!
//! zenoh types the field as `pub type QoS = zextz64!(0x1, false)`
//! (`commons/zenoh-protocol/src/network/declare.rs:67`) — extension id `0x1`,
//! `Z64`-bodied, and NOT mandatory (no `M` flag), so the header byte is
//! `id (0x01) | ENC_Z64 (0x20) = 0x21` for a terminal entry. The encoder writes
//! it exactly when the value differs from `QoSType::DEFAULT`
//! (`commons/zenoh-codec/src/network/declare.rs:105,118`), and a Declare is
//! constructed with `QoSType::DECLARE` — `Priority::Control` (0) plus
//! `CongestionControl::DEFAULT_DECLARE`, which is `Block`
//! (`network/mod.rs:410-411`, `core/mod.rs:599`) — so the ext is written on
//! effectively every Declare zenoh emits.
//!
//! "Effectively" is measured rather than assumed: across
//! `zenoh/src/net/routing/` the pinned 1.5.0 tree (`49c8a53`) constructs a
//! Declare with `ext_qos: ext::QoSType::DECLARE` at 127 sites and with
//! `ext_qos: ext::QoSType::default()` at 3 — two in the client hat's token
//! declares and one in the `p2p_peer` hat's, all of them token declares whose
//! siblings in the same file use `DECLARE`. (The three are named by HAT rather
//! than by `path:line` on purpose: they were counted in `49c8a53`, which is no
//! longer the pin, and `p2p_peer` is not a directory 1.10.0 has — a path written
//! here would look like a claim about the pinned tree and could never resolve
//! against it.) A `stamped` session stamps `DECLARE` on every
//! envelope: it is upstream's rule, the three outliers read as upstream drift
//! against itself rather than a second class, and a Declare that says
//! "Control priority, do not drop" is the one that survives a congested link.
//!
//! ## Two forms, one policy
//!
//! zenoh-pico does NOT write this ext: `_z_n_msg_make_declare` sets
//! `_ext_qos = _Z_N_QOS_DEFAULT` unconditionally
//! (`vendor/zenoh-pico/src/protocol/definitions/network.c:178`), so its encoder's
//! `has_qos_ext` gate (`src/protocol/codec/network.c:390`) is never taken, and it
//! sends every Declare blocking on its own side instead
//! (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_send_declare`). Its DECODER
//! accepts the ext regardless (`_z_declare_decode_extensions`, `network.c:422-425`).
//!
//! Each preset's bytes are its contract, so the session's `declare-qos-ext` policy
//! ([`DeclareQosExt`]) picks the form: `stamped`, zenoh's, writes the ext on every
//! Declare; `implied`, zenoh-pico's, writes none. wz takes a Declare's own send class
//! from its chain (`read_declare_qos`), so the policy is read on both sides: a
//! Declare without the ext reads as [`QOS_DECLARE`] under `implied`, which keeps the
//! session's own Declares at Control and blocking as zenoh-pico keeps its, and as
//! `QosLevel::DEFAULT` under `stamped`, as zenoh's decoder leaves it.
//!
//! ## Why the Interest arm lives in a module named for the Declare
//!
//! `Interest` carries the same extension — `pub type QoS = zextz64!(0x1,
//! false)` again (`network/interest.rs:187`) — and upstream's own Interest
//! CODEC compares it against `declare::ext::QoSType::DEFAULT`
//! (`zenoh-codec/src/network/interest.rs:59,77`), i.e. zenoh itself reaches
//! into the declare module for the Interest's QoS type. One module for both is
//! that fact rather than a convenience.
//!
//! What is NOT shared is the VALUE, and the difference is measured, not
//! assumed. zenoh stamps `DECLARE` on effectively every Declare, but on exactly
//! ONE of its six api-level Interests: the liveliness-subscriber
//! (`api/session.rs:1812`). The SUBSCRIBERS (`:1376`) and QUERYABLES (`:1434`)
//! interests, all three `Final`s (`:1405`, `:1462`, `:1600`) and the liveliness
//! GET (`:2400`, which reaches for `request::ext::QoSType` for an Interest) all
//! use DEFAULT and therefore write nothing. Only the routing-layer HATs use
//! `DECLARE` uniformly. So the Interest arm is a SETTER
//! (`set_interest_qos`) applied at the one builder that earns it, and there
//! is deliberately no `interest_envelope_extensions` twin of
//! `declare_envelope_extensions` — a chain constructor invites every Interest
//! builder to call it, which would be a divergence dressed as parity.
//!
//! ## The Request and Response readers
//!
//! R2594 added `read_request_qos` and `read_response_qos` here for the reason
//! the Interest arm is here: the extension is the same `zextz64!(0x1, false)`
//! on both, read by the same chain scan. The Response is BUILT with its QoS by
//! `response_build` rather than edited afterwards through a setter, because its
//! chain also holds the responder identity and upstream writes qos first.
//!
//! ## Chain order
//!
//! zenoh writes the Declare extensions in id order — qos, then tstamp, then
//! nodeid (`zenoh-codec/src/network/declare.rs:118-129`). The builders stamp
//! qos at construction and `declare_routing_context`
//! appends `ext_nodeid` afterwards, so the production order is `[qos, nodeid]`
//! by construction. `set_declare_qos` re-appends (the shared
//! `ext_nodeid::set_z64_ext` chain edit is retain-then-push), so calling it on
//! a Declare that already carries an `ext_nodeid` reorders the chain; that
//! costs nothing to either decoder — both scan the chain by id — but it does
//! cost byte-parity, which is why the builders and not this setter are the
//! production path.

#[cfg(all(feature = "alloc", feature = "codec-declare"))]
use crate::transport_profile::owned::DeclareOwned;
#[cfg(feature = "alloc")]
use crate::transport_profile::owned::InterestOwned;
#[cfg(feature = "alloc")]
use sce_forge_runtime::codec::{Bounded, CodecError, Maybe};
use wz_codecs::ext_entry::{ExtEntryOwned, ExtEntryOwnedVariant, ExtEntryStorage};
use wz_codecs::ext_zint::ExtZint;

#[cfg(feature = "alloc")]
use crate::ext_nodeid;
use crate::ext_nodeid::EXT_ENC_Z64;
use crate::policy::DeclareQosExt;
use crate::policy_binding::PolicyValue;
use crate::qos::{CongestionControl, Priority};
use crate::sample::QosLevel;

/// The Declare `ext_qos` extension id — zenoh `declare::ext::QoS`,
/// `zextz64!(0x1, false)`.
pub const QOS_EXT_ID: u8 = 0x01;

/// The `ext_qos` header with no further extension following:
/// `id (0x01) | ENC_Z64 (0x20)` = `0x21`. NO `M` flag — upstream declares the
/// extension non-mandatory (`zextz64!(0x1, false)`), unlike `ext_nodeid`'s
/// `zextz64!(0x3, true)`. The chain-continuation `FLAG_Z` (0x80) is layered on
/// by `ext_nodeid::apply_chain_z_bits` when the entry is not last.
pub const QOS_EXT_HEADER: u8 = QOS_EXT_ID | EXT_ENC_Z64;

/// zenoh `QoSType::DECLARE` projected onto wz's own packed-byte type:
/// `Priority::Control` (0) in the low three bits, `CongestionControl::Block`
/// (`CongestionControl::DEFAULT_DECLARE`) in the `nodrop` bit 3, no express —
/// raw `0x08`. Built from the typed enums through the single packer
/// (`QosLevel::from_parts`) rather than written as a literal, so the layout
/// stays owned by one place; the byte itself is pinned by a test.
pub const QOS_DECLARE: QosLevel =
    QosLevel::from_parts(Priority::Control, CongestionControl::Block, false);

/// `form` as a writer or a reader of this build takes it: the build's one form where its
/// domain allows one (the generated policy's own fold, `Bound::get`), so such a build is
/// compiled for that form alone and keeps no branch for the other, whatever reaches it at run
/// time; `form` itself where the domain allows both.
pub(crate) const fn written_form(form: DeclareQosExt) -> DeclareQosExt {
    DeclareForm::of(form).get()
}

/// The form of a session's Declares as a holder keeps it between calls: as a snapshot holds a
/// policy's value (`policy_binding::Bound`), in no byte where the build's domain is one form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeclareForm(
    crate::policy_binding::Bound<DeclareQosExt, { <DeclareQosExt as PolicyValue>::HELD }>,
);

impl DeclareForm {
    /// `form`, read off a snapshot (`SessionPolicy::declare_qos_ext`), so inside the build's
    /// domain; a build of one form keeps nothing and answers that form.
    pub const fn of(form: DeclareQosExt) -> Self {
        Self(crate::policy_binding::Bound::inside(form))
    }

    /// The form held: the build's one form where its domain allows one.
    pub const fn get(self) -> DeclareQosExt {
        self.0.get()
    }
}

/// The Declare ENVELOPE header a writer of `form` emits: `N_MID_DECLARE`, with the `Z`
/// chain bit exactly when `form` stamps the `ext_qos` of [`QOS_DECLARE`]. The bit and the
/// chain are two halves of one fact, so they are named together here, and the one writer of a
/// declaration (`lent_control`) and the leaving engine's owned builders both read this one
/// function: a writer that set one without the other would emit a header promising extensions
/// that are not there, which the peer reads as a truncated message rather than as a missing
/// field.
#[cfg(feature = "codec-declare")]
pub const fn declare_envelope_header(form: DeclareQosExt) -> u8 {
    match written_form(form) {
        DeclareQosExt::Stamped => {
            wz_codecs::wire_const::N_MID_DECLARE | crate::ext_nodeid::MESSAGE_FLAG_Z
        }
        DeclareQosExt::Implied => wz_codecs::wire_const::N_MID_DECLARE,
    }
}

/// The QoS a Declare that carries no `ext_qos` is read at by a session of `form`: what
/// zenoh's decoder leaves under `stamped`, and under `implied` the declaration's QoS
/// zenoh-pico sends its own Declares at, which is what a Declare of that form means.
pub const fn unstamped_declare_qos(form: DeclareQosExt) -> QosLevel {
    match written_form(form) {
        DeclareQosExt::Stamped => QosLevel::DEFAULT,
        DeclareQosExt::Implied => QOS_DECLARE,
    }
}

/// Build the `ext_qos` extension entry carrying `qos`. Terminal header (the
/// caller's chain normalisation via `ext_nodeid::apply_chain_z_bits` sets the
/// continuation bit if another entry follows).
pub fn qos_ext<S: ExtEntryStorage>(qos: QosLevel) -> ExtEntryOwned<S> {
    ExtEntryOwned {
        header: QOS_EXT_HEADER,
        body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint {
            value: qos.raw as u64,
        }),
    }
}

/// The Declare envelope's extension chain as an owned builder of `form` (the leaving engine's)
/// emits it: under `stamped` exactly one entry,
/// the `ext_qos` carrying [`QOS_DECLARE`], and under `implied` none. The single place
/// the "what does a freshly built Declare carry" question is answered, so a new builder
/// cannot forget it by copying a stale literal.
///
/// R311y802 — `#[inline(never)]` is load-bearing, and it is a FOOTPRINT
/// decision rather than a style one. R311y801 shipped this function inlinable
/// and Layer F redded on the codec-close lane, whose elision collapsed from
/// +1776B to -192B; bisecting to this one file restored it, and the attribute
/// fixes it while keeping the feature.
///
/// The MECHANISM is not the obvious one and was measured rather than assumed.
/// Inlining fifteen copies of a one-element `Vec` is not what cost the bytes:
/// with the attribute the BASELINE binary shrinks only 152B (2711088 ->
/// 2710936). What it costs is CONFIGURATION-DEPENDENCE — the `minus-codec-close`
/// build shrinks 2184B (2711296 -> 2709112), because in that feature set (which
/// also drops `transport-multicast` and the `domain-*` umbrellas) LLVM chose to
/// inline at all fifteen sites and in the baseline it did not. A codec's
/// measured elision is a DIFFERENCE between two builds, so a function whose
/// inlining decision flips between them is charged to whichever feature the
/// lane is measuring. Out-of-line, the decision cannot flip: codec-close's
/// elision reads +1824B, against +1792B for a tree with this whole envelope
/// change reverted.
#[cfg(feature = "alloc")]
#[inline(never)]
pub fn declare_envelope_extensions<
    L: sce_forge_runtime::codec::FromEntries<ExtEntryOwned>,
    const MAX: usize,
    const MIN: usize,
>(
    form: DeclareQosExt,
) -> Maybe<Bounded<L, MAX, MIN>> {
    match written_form(form) {
        DeclareQosExt::Stamped => Some(crate::held_list::one_entry(qos_ext(QOS_DECLARE))),
        DeclareQosExt::Implied => None,
    }
    .into()
}

/// Read the `ext_qos` out of a message's extension chain. `QosLevel::DEFAULT`
/// when absent — zenoh's omit-on-DEFAULT convention read back the way its
/// decoder does (the field simply keeps its default), which is also what every
/// Declare from a pico peer means.
///
/// Carrier-agnostic because the chain is: the two public readers below differ
/// only in which struct's field they hand over.
#[cfg(feature = "alloc")]
fn read_qos_chain<S: ExtEntryStorage>(
    exts: &impl crate::held_list::HeldList<ExtEntryOwned<S>>,
) -> QosLevel {
    read_qos_in(exts.entries())
}

/// [`read_qos_chain`] over any chain a reader can ask, the owned one or one
/// read where its message lies (a Request the in-place receive path lends):
/// the one rule both read the `ext_qos` by.
// Out of line: the reader of each message kind is this walk over its chain, and each inlined copy
// was a body of its own.
#[cfg(feature = "alloc")]
#[inline(never)]
pub(crate) fn read_qos_in<E: crate::ext_view::ExtEntryView>(exts: Option<&[E]>) -> QosLevel {
    exts.map_or(QosLevel::DEFAULT, read_qos_of)
}

/// [`read_qos_in`] over the entries a chain yields, by reference or by value (a chain walked where
/// its frame lies).
#[cfg(feature = "alloc")]
pub(crate) fn read_qos_of<E: crate::ext_view::ExtEntryView>(
    exts: impl IntoIterator<Item = E>,
) -> QosLevel {
    qos_of_raw(ext_nodeid::read_z64_of(exts, QOS_EXT_HEADER))
}

/// The QoS an `ext_qos` entry's integer says, or the default when the chain held none: the one
/// rule every reader of the extension maps its answer by, whether it walked the chain for this
/// extension alone ([`read_qos_of`]) or for several at once.
#[cfg(any(
    feature = "alloc",
    all(feature = "codec-request", feature = "storage-profile")
))]
pub(crate) fn qos_of_raw(raw: Option<u64>) -> QosLevel {
    raw.map(|v| QosLevel::from_raw(v as u8))
        .unwrap_or(QosLevel::DEFAULT)
}

/// Set the `ext_qos` in a message's extension chain and sync that message's
/// header `Z` bit. `QosLevel::DEFAULT` REMOVES the entry — zenoh's
/// omit-on-DEFAULT encode gate expressed as a chain edit, so a round-trip
/// through the wire and back is idempotent.
///
/// The header byte is passed in rather than the message, because WHICH header
/// carries the bit is the only thing the Declare and Interest arms do not
/// share; everything above it does, which is why it is one function.
///
/// An `Err` is a chain at its bound with no room for the entry
/// ([`crate::held_list::edit_chain`]): the message cannot be sent. The protocol
/// bounds a message's chain by nothing (its `MAX` is `usize::MAX`), so on a
/// message's chain the entry always fits and this does not err.
#[cfg(feature = "alloc")]
fn set_qos_chain<
    S: ExtEntryStorage,
    L: crate::held_list::GrowableList<ExtEntryOwned<S>>,
    const MAX: usize,
    const MIN: usize,
>(
    exts: &mut Maybe<Bounded<L, MAX, MIN>>,
    header: &mut u8,
    qos: QosLevel,
) -> Result<(), CodecError> {
    let value = if qos == QosLevel::DEFAULT {
        None
    } else {
        Some(qos.raw as u64)
    };
    let present = crate::held_list::edit_chain(exts, |chain| {
        ext_nodeid::set_z64_ext(chain, QOS_EXT_HEADER, value)
    })?;
    ext_nodeid::sync_header_z(header, present);
    Ok(())
}

/// Read an `Interest`'s `ext_qos`. Absent means `QosLevel::DEFAULT`, which is
/// what six of upstream's seven api-level Interests mean on the wire — and what
/// NONE of its six routing-hat propagation sites mean, every one of which
/// stamps `QoSType::INTEREST` (R2316 re-measured both populations against the
/// pinned 1.10.0 reference; the earlier "five of six" was the 1.5.0-era count).
#[cfg(feature = "alloc")]
pub fn read_interest_qos(interest: &InterestOwned) -> QosLevel {
    read_qos_chain(&interest.extensions)
}

/// Set an `Interest`'s `ext_qos` (`QosLevel::DEFAULT` removes it).
#[cfg(feature = "alloc")]
pub fn set_interest_qos(interest: &mut InterestOwned, qos: QosLevel) -> Result<(), CodecError> {
    set_qos_chain(&mut interest.extensions, &mut interest.header, qos)
}

/// Read a Declare's `ext_qos` as a session of `form` reads it: the value its chain
/// carries, or [`unstamped_declare_qos`] when it carries none, as every Declare an
/// `implied` writer (a zenoh-pico peer, or a session of that form) emits.
#[cfg(all(feature = "alloc", feature = "codec-declare"))]
pub fn read_declare_qos(declare: &DeclareOwned, form: DeclareQosExt) -> QosLevel {
    use crate::held_list::HeldList;
    read_declare_qos_in(declare.extensions.entries(), form)
}

/// The QoS a Declare's chain carries, the default where it carries none, as upstream's decoder
/// leaves it and its stats read it: the band a received Declare is counted under. Not the class
/// a session of the `implied` form takes a Declare at, which is [`read_declare_qos`].
#[cfg(all(feature = "alloc", feature = "codec-declare"))]
pub fn carried_declare_qos(declare: &DeclareOwned) -> QosLevel {
    read_qos_chain(&declare.extensions)
}

/// [`read_declare_qos`] over any chain a reader can ask, the owned one or one read where
/// its message lies.
#[cfg(all(feature = "alloc", feature = "codec-declare"))]
pub(crate) fn read_declare_qos_in<E: crate::ext_view::ExtEntryView>(
    exts: Option<&[E]>,
    form: DeclareQosExt,
) -> QosLevel {
    exts.and_then(|exts| ext_nodeid::read_z64_of(exts, QOS_EXT_HEADER))
        .map_or(unstamped_declare_qos(form), |raw| {
            QosLevel::from_raw(raw as u8)
        })
}

/// Set a Declare's `ext_qos` (`QosLevel::DEFAULT` REMOVES it).
#[cfg(all(feature = "alloc", feature = "codec-declare"))]
pub fn set_declare_qos(declare: &mut DeclareOwned, qos: QosLevel) -> Result<(), CodecError> {
    set_qos_chain(&mut declare.extensions, &mut declare.header, qos)
}

/// R2594 — read a `Request`'s `ext_qos`: the QoS the QUERY arrived with, and
/// therefore the QoS every reply to it starts from.
///
/// The same extension again — `pub type QoS = zextz64!(0x1, false)` on the
/// Request — and the same absent-means-DEFAULT read. It matters here in a way
/// it does not for a Declare: upstream seeds each reply's QoS from this value
/// (`zenoh/src/api/builders/reply.rs` @ `qos: query.inner.qos.into(),`, fed by
/// `msg.ext_qos` when the query is remote), and a stock `get` sends
/// `QoSType::REQUEST`, whose `Block` makes it non-DEFAULT, so the reply
/// carries the extension too.
#[cfg(all(feature = "alloc", feature = "codec-request"))]
pub fn read_request_qos(request: &crate::wire::RequestOwned) -> QosLevel {
    read_qos_chain(&request.extensions)
}

/// R2825 — read a `Push`'s `ext_qos`. Absent means `QosLevel::DEFAULT`, as
/// upstream's decoder leaves the field. Read by the stats registry, whose
/// `priority` label is the message's own band
/// (`zenoh/src/net/routing/dispatcher/stats.rs` @ `self.ext_qos.get_priority()`).
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn read_push_qos(push: &crate::wire::PushOwned) -> QosLevel {
    read_qos_chain(&push.extensions)
}

/// Set a `Push`'s `ext_qos` in place (`QosLevel::DEFAULT` REMOVES it, the omit-on-DEFAULT gate every
/// setter here applies). The QoS overwrite of a node's interceptors rewrites a message with this on
/// its way through (`zenoh/src/net/routing/interceptor/qos_overwrite.rs` @
/// `self.overwrite_qos(QosOverwriteMessage::Put, ext_qos);`).
#[cfg(all(feature = "alloc", feature = "codec-push"))]
pub fn set_push_qos(push: &mut crate::wire::PushOwned, qos: QosLevel) -> Result<(), CodecError> {
    set_qos_chain(&mut push.extensions, &mut push.header, qos)
}

/// Set a `Request`'s `ext_qos` in place, as `set_push_qos` does a `Push`'s.
#[cfg(all(feature = "alloc", feature = "codec-request"))]
pub fn set_request_qos(
    request: &mut crate::wire::RequestOwned,
    qos: QosLevel,
) -> Result<(), CodecError> {
    set_qos_chain(&mut request.extensions, &mut request.header, qos)
}

/// R2825 — read an `OAM`'s `ext_qos`. Absent means `QosLevel::DEFAULT`.
#[cfg(feature = "alloc")]
pub fn read_oam_qos(oam: &crate::transport_profile::owned::OamOwned) -> QosLevel {
    read_qos_chain(&oam.extensions)
}

/// R2594 — read a `Response`'s `ext_qos`. Absent means `QosLevel::DEFAULT`.
///
/// The dispatch reads the band and the express bit off the Response itself
/// through this, so a reply built here and a Response relayed from another
/// node go out on the QoS they CARRY rather than on a constant the send seam
/// chose.
///
/// R2906 — what a RELAYED Response carries is the QUERIER's QoS, not the
/// answerer's: upstream re-stamps it on the way back
/// (`zenoh/src/net/routing/dispatcher/queries.rs` @
/// `msg.ext_qos = query.src_qos;`). This paragraph used to say the relay
/// forwards `msg.ext_qos` unchanged, which is what wz did and upstream does
/// not; [`relay_response`](crate::response_build::relay_response) now stamps
/// it through [`set_response_qos`].
#[cfg(all(feature = "alloc", feature = "codec-response"))]
pub fn read_response_qos(response: &crate::wire::ResponseOwned) -> QosLevel {
    read_qos_chain(&response.extensions)
}

/// R2906 — set a `Response`'s `ext_qos` in place, keeping every other entry
/// of its chain (responder id, timestamp, timestamp stack) as it was.
/// `QosLevel::DEFAULT` REMOVES the entry, the omit-on-DEFAULT gate every other
/// setter here applies.
///
/// The entry goes FIRST rather than last, which is why this does not share
/// `set_qos_chain`'s append: upstream's Response encoder writes `ext_qos`
/// ahead of `ext_tstamp`, `ext_respid` and `ext_ts_stack`
/// (`commons/zenoh-codec/src/network/response.rs` @
/// `if ext_qos != &ext::QoSType::DEFAULT {`), so a relayed reply whose chain
/// already holds a responder id would otherwise leave here in an order no
/// upstream router emits. Receivers accept either order; the bytes are what
/// a capture compares.
#[cfg(all(feature = "alloc", feature = "codec-response"))]
pub fn set_response_qos(
    response: &mut crate::wire::ResponseOwned,
    qos: QosLevel,
) -> Result<(), CodecError> {
    crate::held_list::edit_chain(&mut response.extensions, |exts| {
        if let Some(list) = exts.as_mut() {
            list.retain(|e| crate::ext_header::ext_eid(e.header) != QOS_EXT_HEADER);
        }
        if qos != QosLevel::DEFAULT {
            exts.get_or_insert_with(alloc::vec::Vec::new)
                .insert(0, qos_ext(qos));
        }
        if exts.as_ref().is_some_and(|list| list.is_empty()) {
            *exts = None;
        }
        if let Some(list) = exts.as_mut() {
            ext_nodeid::apply_chain_z_bits(list);
        }
    })?;
    ext_nodeid::sync_header_z(&mut response.header, response.extensions.is_some());
    Ok(())
}

/// R2595 — read a `ResponseFinal`'s `ext_qos`. Absent means `QosLevel::DEFAULT`,
/// which is what every final from a pico peer means: pico writes none.
#[cfg(all(feature = "alloc", feature = "codec-response-final"))]
pub fn read_response_final_qos(
    response_final: &crate::transport_profile::owned::ResponseFinalOwned,
) -> QosLevel {
    read_qos_chain(&response_final.extensions)
}

/// R2595 — set a `ResponseFinal`'s `ext_qos` (`QosLevel::DEFAULT` REMOVES it,
/// leaving the minimal envelope byte-for-byte). Unlike the Response, whose
/// chain also holds the responder identity and is therefore built in one place,
/// a final's chain holds this and nothing else, so the setter IS the builder's
/// emit step.
#[cfg(all(feature = "alloc", feature = "codec-response-final"))]
pub fn set_response_final_qos(
    response_final: &mut crate::transport_profile::owned::ResponseFinalOwned,
    qos: QosLevel,
) -> Result<(), CodecError> {
    set_qos_chain(
        &mut response_final.extensions,
        &mut response_final.header,
        qos,
    )
}

/// The Interest arm's own tests — separate from the Declare module below
/// because that one needs `codec-declare` and `wz_codecs::interest` does not.
/// The PAIR is the arm here: the liveliness SUBSCRIBER carries the ext and the
/// liveliness GET does not, and a test that only asserted the first would pass
/// just as well against a build that stamped every Interest. The builders and
/// the reader are the owned Interest's, which only the heap profile has.
#[cfg(all(test, feature = "alloc"))]
mod interest_tests {
    use super::*;
    use crate::ext_nodeid::MESSAGE_FLAG_Z;
    use crate::interest_build::{
        build_interest_final, build_interest_liveliness_get, build_interest_liveliness_subscriber,
        build_interest_subscribers,
    };

    #[test]
    fn the_liveliness_subscriber_interest_carries_the_declare_qos() {
        let i = build_interest_liveliness_subscriber(4, true, 0, Some("live/**")).expect("build");
        assert_eq!(read_interest_qos(&i), QOS_DECLARE);
        assert_eq!(i.header & MESSAGE_FLAG_Z, MESSAGE_FLAG_Z);
        assert_eq!(i.extensions.as_option().map(|e| e.len()), Some(1));
    }

    /// The discriminating half. Upstream's liveliness GET
    /// (`api/session.rs:2400`) leaves the field at DEFAULT — it even reaches
    /// for `request::ext::QoSType` to say so — so wz must write nothing here
    /// even though the GET shares its whole body with the subscriber above.
    #[test]
    fn the_liveliness_get_interest_carries_no_qos() {
        let i = build_interest_liveliness_get(4, 0, Some("live/**")).expect("build");
        assert_eq!(read_interest_qos(&i), QosLevel::DEFAULT);
        assert!(i.extensions.is_none());
        assert_eq!(i.header & MESSAGE_FLAG_Z, 0);
    }

    /// The subscribers interest (`api/session.rs:1376`) and the Final
    /// (`:1405`) are the other two shapes wz emits, and upstream leaves both at
    /// DEFAULT.
    #[test]
    fn the_subscribers_and_final_interests_carry_no_qos() {
        let subs = build_interest_subscribers(7, true, true, 0, Some("demo/**")).expect("build");
        assert!(subs.extensions.is_none());
        assert_eq!(subs.header & MESSAGE_FLAG_Z, 0);

        let fin = build_interest_final(7);
        assert!(fin.extensions.is_none());
        assert_eq!(fin.header & MESSAGE_FLAG_Z, 0);
    }

    /// The Interest codec writes its extensions AFTER the body (id, options,
    /// wire_expr) — the opposite of the Declare, where they precede it
    /// (`zenoh-codec/src/network/interest.rs:65-88` vs `declare.rs:111-132`).
    /// The wz generated field order is the same, and this pins that the ext
    /// lands at the TAIL rather than being spliced into the body.
    ///
    /// `codec-declare`-gated for the same reason `interest_build`'s own wire
    /// vectors are: `TestWire for InterestOwned` is emitted under that feature
    /// in `wz-codecs-test-support` (lib.rs:64-68), not under an interest one.
    #[cfg(feature = "codec-declare")]
    #[test]
    fn the_interest_qos_ext_trails_the_body_on_the_wire() {
        use wz_codecs_test_support::TestWire;

        let i = build_interest_liveliness_subscriber(4, true, 0, Some("live")).expect("build");
        let wire = i.wire();
        // LITERAL bytes, not the constants: every other Interest vector in this
        // tree derives its tail from `QOS_EXT_HEADER`, so without one literal
        // pin on this plane a wrong constant would move the Interest wire with
        // nothing to catch it (measured — falsify probe 3 redded only the
        // Declare-side literal goldens).
        assert_eq!(
            &wire[wire.len() - 2..],
            &[0x21, 0x08],
            "the ext_qos entry (id 0x01 | ENC_Z64, QoSType::DECLARE) is the \
             last thing on an Interest's wire"
        );
        assert_eq!(wire[0] & MESSAGE_FLAG_Z, MESSAGE_FLAG_Z, "header Z set");
    }
}

/// The setters of a `Push`'s and a `Request`'s `ext_qos`: what is set is what is read back, the
/// other entries of the chain stay, and the default removes the entry and its header bit.
#[cfg(all(
    test,
    feature = "alloc",
    feature = "codec-push",
    feature = "codec-request"
))]
mod overwrite_tests {
    use super::*;
    use crate::ext_nodeid::MESSAGE_FLAG_Z;
    use crate::push_build::build_push_literal;
    #[cfg(feature = "request-query")]
    use crate::request_build::build_request_query;

    fn express_real_time() -> QosLevel {
        QosLevel::from_parts(Priority::RealTime, CongestionControl::Block, true)
    }

    #[test]
    fn a_push_carries_the_qos_it_was_set_to_and_loses_it_on_the_default() {
        let mut push = build_push_literal("demo/k", b"v").expect("build");
        assert_eq!(read_push_qos(&push), QosLevel::DEFAULT);
        set_push_qos(&mut push, express_real_time()).unwrap();
        assert_eq!(read_push_qos(&push), express_real_time());
        assert_eq!(push.header & MESSAGE_FLAG_Z, MESSAGE_FLAG_Z);
        set_push_qos(&mut push, QosLevel::DEFAULT).unwrap();
        assert_eq!(read_push_qos(&push), QosLevel::DEFAULT);
        assert_eq!(push.header & MESSAGE_FLAG_Z, 0);
        assert!(push.extensions.is_none());
    }

    /// The Request is a Query's, which only a build that writes Query bodies makes.
    #[cfg(feature = "request-query")]
    #[test]
    fn a_request_carries_the_qos_it_was_set_to_and_loses_it_on_the_default() {
        let mut request = build_request_query(
            7,
            crate::wire_key::WireKey::literal("demo/k").expect("a literal key"),
        )
        .expect("build");
        set_request_qos(&mut request, express_real_time()).unwrap();
        assert_eq!(read_request_qos(&request), express_real_time());
        set_request_qos(&mut request, QosLevel::DEFAULT).unwrap();
        assert_eq!(read_request_qos(&request), QosLevel::DEFAULT);
    }
}

#[cfg(all(test, feature = "alloc", feature = "codec-declare"))]
mod tests {
    use super::*;
    use crate::declare_routing_context::set_declare_source;
    use crate::ext_nodeid::{EXT_FLAG_M, EXT_FLAG_Z, MESSAGE_FLAG_Z};

    /// The packed byte is `Priority::Control | nodrop` = 8, the same value
    /// `linkstate_oam` pins for `QoSType::OAM` (identical components) and the
    /// value zenoh's `QoSType::DECLARE` carries. Stated as a literal HERE and
    /// derived from the typed enums in the const, so a change to either side
    /// has to face the other.
    #[test]
    fn declare_qos_packs_to_control_plus_nodrop() {
        assert_eq!(QOS_DECLARE.raw, 0x08);
        assert_eq!(QOS_DECLARE.priority(), Priority::Control);
        assert_eq!(QOS_DECLARE.congestion(), CongestionControl::Block);
        assert!(!QOS_DECLARE.is_express());
        // ... and it is NOT the DEFAULT, which is what makes zenoh write it.
        assert_ne!(QOS_DECLARE, QosLevel::DEFAULT);
    }

    /// The header byte is non-mandatory, unlike ext_nodeid's. Getting the `M`
    /// flag wrong is invisible on the happy path and only surfaces when a peer
    /// does not understand the extension: with `M` set, zenoh-pico's
    /// `_z_msg_ext_unknown_error` REJECTS the whole message
    /// (`src/protocol/codec/network.c:431-432`) instead of skipping the entry.
    #[test]
    fn qos_ext_header_is_optional_z64_not_mandatory() {
        assert_eq!(QOS_EXT_HEADER, 0x21);
        assert_eq!(QOS_EXT_HEADER & EXT_FLAG_M, 0, "ext_qos is not mandatory");
        assert_eq!(QOS_EXT_HEADER & EXT_FLAG_Z, 0, "terminal entry");
    }

    /// The declaration of the keyexpr `suffix` as `id`, as the session's one writer writes it in
    /// `form`.
    #[cfg(any(
        feature = "declare-keyexpr",
        feature = "declare-relay",
        feature = "session-multicast"
    ))]
    fn written_keyexpr(
        form: DeclareQosExt,
        id: crate::wire_id::ExprId,
        suffix: &str,
    ) -> DeclareOwned {
        crate::lent_control::LentDeclaration::Keyexpr {
            mapping_id: core::num::NonZero::new(id).expect("a keyexpr id"),
            suffix,
        }
        .written_as(form)
        .read_back()
        .expect("written")
    }

    #[cfg(any(
        feature = "declare-keyexpr",
        feature = "declare-relay",
        feature = "session-multicast"
    ))]
    #[test]
    fn a_written_declare_carries_the_declare_qos() {
        let d = written_keyexpr(DeclareQosExt::Stamped, 3, "demo/example");
        assert_eq!(read_declare_qos(&d, DeclareQosExt::Stamped), QOS_DECLARE);
        assert_eq!(
            d.header & MESSAGE_FLAG_Z,
            MESSAGE_FLAG_Z,
            "the envelope header must flag the chain"
        );
    }

    /// A session of the `implied` form writes a Declare with no `ext_qos` and no `Z` bit, as
    /// zenoh-pico writes one, and reads a Declare that carries none at the declare QoS, where a
    /// `stamped` session reads it at the default as zenoh does; a stamped Declare reads the same
    /// in both forms, and what the wire carries (`carried_declare_qos`) is the default. A build
    /// whose domain holds only `stamped` stamps whatever form it is asked. Turned red by a reader
    /// that ignores the form (`read_declare_qos_in`) or a writer that stamps under `implied`.
    #[cfg(any(
        feature = "declare-keyexpr",
        feature = "declare-relay",
        feature = "session-multicast"
    ))]
    #[test]
    fn an_unstamped_declare_is_read_by_the_sessions_form() {
        let stamped = written_keyexpr(DeclareQosExt::Stamped, 3, "demo/k");
        let implied = written_keyexpr(DeclareQosExt::Implied, 3, "demo/k");
        assert_eq!(
            read_declare_qos(&stamped, DeclareQosExt::Implied),
            QOS_DECLARE
        );
        assert_eq!(
            read_declare_qos(&stamped, DeclareQosExt::Stamped),
            QOS_DECLARE
        );
        if !<DeclareQosExt as PolicyValue>::DOMAIN.contains(DeclareQosExt::Implied) {
            assert_eq!(implied.header, stamped.header, "folded to the one form");
            assert_eq!(
                read_declare_qos(&implied, DeclareQosExt::Implied),
                QOS_DECLARE
            );
            return;
        }
        assert_eq!(implied.header, wz_codecs::wire_const::N_MID_DECLARE);
        assert_eq!(implied.header & MESSAGE_FLAG_Z, 0, "no chain to flag");
        assert!(implied.extensions.is_none(), "no ext_qos under implied");
        assert_eq!(
            read_declare_qos(&implied, DeclareQosExt::Implied),
            QOS_DECLARE
        );
        assert_eq!(
            read_declare_qos(&implied, DeclareQosExt::Stamped),
            QosLevel::DEFAULT
        );
        assert_eq!(carried_declare_qos(&implied), QosLevel::DEFAULT);
        assert_eq!(carried_declare_qos(&stamped), QOS_DECLARE);
    }

    /// A session of an ABI that stands in for an original opens at that original's own form
    /// where the build's domain holds it and the environment states no form, and at the build
    /// default otherwise: `implied` for zenoh-pico, `stamped` for zenoh and zenoh-c, whose
    /// sessions make each Declare at `QoSType::DECLARE` (`zenoh/src/api/session.rs` @
    /// `ext_qos: declare::ext::QoSType::DECLARE,`), which their codec writes because it is not
    /// the default. Turned red by an original value of `declare-qos-ext` in
    /// `deploy/wz-config.toml` that is not the original's own.
    #[test]
    fn a_session_of_an_original_opens_at_its_own_declare_form() {
        use crate::policy::{Original, SessionPolicy};
        for (original, own) in [
            (Original::ZenohPico, DeclareQosExt::Implied),
            (Original::Zenoh, DeclareQosExt::Stamped),
            (Original::ZenohC, DeclareQosExt::Stamped),
        ] {
            let expected =
                if !DeclareQosExt::STATED && <DeclareQosExt as PolicyValue>::DOMAIN.contains(own) {
                    own
                } else {
                    <DeclareQosExt as PolicyValue>::DEFAULT
                };
            assert_eq!(
                SessionPolicy::of_original(original).declare_qos_ext(),
                expected,
                "{original:?}"
            );
        }
    }

    #[test]
    fn setting_the_default_removes_the_ext_and_clears_the_header_bit() {
        let mut d = fx::stamped(fx::declare(fx::decl_kexpr(3, "demo/example")));
        set_declare_qos(&mut d, QosLevel::DEFAULT).unwrap();
        assert!(d.extensions.is_none(), "omit-on-DEFAULT drops the sole ext");
        assert_eq!(d.header & MESSAGE_FLAG_Z, 0);
        // Reading it back still answers DEFAULT — the encode gate and the read
        // are two halves of the same convention.
        assert_eq!(
            read_declare_qos(&d, DeclareQosExt::Stamped),
            QosLevel::DEFAULT
        );
    }

    /// The production chain order: qos is stamped by the writer, nodeid is
    /// appended by the forward seam, and zenoh writes them in that order.
    #[test]
    fn qos_precedes_nodeid_in_the_production_chain() {
        let mut d = fx::stamped(fx::declare(fx::decl_subscriber(0, 0, Some("demo/sub"))));
        set_declare_source(&mut d, 7).unwrap();
        let exts = d.extensions.as_option().expect("chain present");
        assert_eq!(exts.len(), 2);
        assert_eq!(exts[0].header, QOS_EXT_HEADER | EXT_FLAG_Z, "qos leads");
        assert_eq!(exts[1].header, 0x33, "nodeid terminates");
        assert_eq!(read_declare_qos(&d, DeclareQosExt::Stamped), QOS_DECLARE);
        assert_eq!(crate::declare_routing_context::read_declare_source(&d), 7);
    }

    /// Byte-parity against the zenoh wire for the simplest Declare wz emits.
    /// Derived from `zenoh-codec/src/network/declare.rs` (header, then exts,
    /// then body) and `zenoh-pico`'s `_z_msg_ext_encode_zint` (header byte then
    /// a VLE value) — the same derivation the ext_nodeid golden uses.
    #[cfg(any(
        feature = "declare-keyexpr",
        feature = "declare-relay",
        feature = "session-multicast"
    ))]
    #[test]
    fn declare_kexpr_with_qos_matches_the_zenoh_golden_bytes() {
        use wz_codecs_test_support::TestWire;

        let d = written_keyexpr(DeclareQosExt::Stamped, 3, "demo/example");
        let mut expected = alloc::vec![
            0x9E, // Declare header: N_MID_DECLARE 0x1E | Z 0x80 (ext chain)
            0x21, // ext_qos header: id 0x01 | ENC_Z64 0x20 (terminal, no M)
            0x08, // QoSType::DECLARE -> Control | nodrop -> VLE(8)
            0x20, // DeclKexpr header: MID 0x00 | N 0x20
            0x03, // mapping id 3 -> VLE
            0x00, // wireexpr mapping id 0 -> VLE (literal sentinel)
            0x0C, // suffix_len 12 -> VLE
        ];
        expected.extend_from_slice(b"demo/example");
        assert_eq!(d.wire(), expected);
    }

    /// The ext survives the wz codec round-trip, which is the property a peer
    /// actually depends on: the decoder must not silently swallow the chain and
    /// hand the body back as if the Declare had carried nothing.
    #[test]
    fn the_qos_ext_survives_the_wire_round_trip() {
        use sce_forge_runtime::codec::SceCursor;
        use wz_codecs::lent::Declare;
        use wz_codecs_test_support::TestWire;

        let d = fx::stamped(fx::declare(fx::decl_subscriber(9, 0, Some("demo/sub"))));
        let bytes = d.wire();
        let mut cursor = SceCursor::new(&bytes);
        let decoded = Declare::decode(&mut cursor)
            .and_then(|x| x.try_into_owned_in::<crate::transport_profile::TransportStorage>())
            .expect("decode declare");
        assert_eq!(
            read_declare_qos(&decoded, DeclareQosExt::Stamped),
            QOS_DECLARE
        );
        assert!(matches!(
            decoded.body,
            wz_codecs::declare::DeclareOwnedVariant::CodecZenohDeclSubscriber(_)
        ));
    }
}
