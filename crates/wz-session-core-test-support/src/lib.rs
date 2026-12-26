// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Test fixture builders for the four `wz-session-core::declare/*`
//! registries. Consumed exclusively by the AP-side
//! `#[cfg(test)] mod tests` blocks in
//! `wz-runtime-tokio/src/declare/{subscriber, queryable, liveliness,
//! liveliness_subscriber, cross_tests}.rs`.
//!
//! R311dr-sibling entry — the body migrated unchanged from
//! `wz-session-core/src/declare/test_helpers.rs` (intermediate R311dr
//! home) to this sibling crate. The intermediate feature-gated module
//! reintroduced the production-crate-feature-flag anti-pattern that
//! R71 already ratified out (see `wz-runtime-tokio-test-support`
//! header for the original R71 rationale). This crate restores R71
//! shape: production wz-session-core builds carry zero test-only
//! code paths regardless of workspace-level Cargo feature unification.
//!
//! Why a second sibling at this tier (not folded into
//! `wz-runtime-tokio-test-support`): the declare/* fixture builders
//! reach only wz-codecs types, while the R71 sibling reaches the
//! full Lua + tokio + Session surface. Folding would inflate the
//! transitive dev-dep graph for every declare/* test mod
//! unnecessarily, breaking the production-tier separation
//! (wz-codecs + wz-session-core sit a tier below wz-runtime-tokio).
//!
//! SCE borrowed-view + into_owned absorb: the registries store decoded
//! messages as the lifetime-free `*Owned` codec mirrors
//! (`NetworkMessage::Declare(Box<DeclareOwned>)`), so the `Decl*`
//! fixtures return the owned form. They are built through the borrowed
//! zero-copy `Foo<'a>` view (which derives `Default`) and projected via
//! `into_owned()`; the borrow is over the caller's `suffix: &str`, lives
//! only inside the builder, and is consumed by `into_owned`. The
//! `Undecl*` bodies carry no borrowed field, so SCE emits no `*Owned`
//! mirror for them — they are already lifetime-free and used directly.
//! `DeclareOwned` has no `Default`, so every envelope builder goes through
//! `envelope`, which writes the header a peer writes (`N_MID_DECLARE`, and
//! `I` when the Declare answers an interest) with no extension chain: a test
//! of a build that lends its records encodes the message and walks the bytes
//! (`driver_loop::deliver_frame`), and a header of no MID is a record that
//! walk never hands on.

#[cfg(test)]
use wz_test_panics as _;

use wz_codecs::declare::DeclareOwnedVariant;
use wz_codecs::ext_entry::ExtEntryOwnedVariant;
use wz_codecs::ext_zint::ExtZint;
use wz_codecs::interest::InterestHeaderCOrF;
use wz_codecs::lent::{
    DeclFinal, DeclKexpr, DeclQueryable, DeclSubscriber, DeclToken, Interest, InterestBody,
    UndeclKexpr, UndeclQueryable, UndeclSubscriber, UndeclToken, Wireexpr, WireexprLocal,
    WireexprNonlocal, WireexprVariant,
};
use wz_codecs::{Bounded, Heap, Maybe, SceCursor, Text};

// The fixtures are owned on the heap, the profile the registries under test
// hold a decoded message in on every build that compiles them.
type DeclFinalOwned = wz_codecs::decl_final::DeclFinalOwned<Heap>;
type DeclKexprOwned = wz_codecs::decl_kexpr::DeclKexprOwned<Heap>;
type DeclQueryableOwned = wz_codecs::decl_queryable::DeclQueryableOwned<Heap>;
type DeclSubscriberOwned = wz_codecs::decl_subscriber::DeclSubscriberOwned<Heap>;
type DeclTokenOwned = wz_codecs::decl_token::DeclTokenOwned<Heap>;
type DeclareOwned = wz_codecs::declare::DeclareOwned<Heap>;
type ExtEntryOwned = wz_codecs::ext_entry::ExtEntryOwned<Heap>;
type ExtZbufOwned = wz_codecs::ext_zbuf::ExtZbufOwned<Heap>;
type InterestOwned = wz_codecs::interest::InterestOwned<Heap>;
type UndeclKexprOwned = wz_codecs::undecl_kexpr::UndeclKexprOwned<Heap>;
type UndeclQueryableOwned = wz_codecs::undecl_queryable::UndeclQueryableOwned<Heap>;
type UndeclSubscriberOwned = wz_codecs::undecl_subscriber::UndeclSubscriberOwned<Heap>;
type UndeclTokenOwned = wz_codecs::undecl_token::UndeclTokenOwned<Heap>;

/// A `Declare` envelope around `body` with the header a peer writes for it:
/// `N_MID_DECLARE`, with `I` when it answers the interest `interest_id`, and no
/// `Z` since it carries no extension chain.
fn envelope(interest_id: Option<u64>, body: DeclareOwnedVariant<Heap>) -> DeclareOwned {
    let mut header = wz_codecs::wire_const::N_MID_DECLARE;
    if interest_id.is_some() {
        header |= wz_codecs::wire_const::FLAG_N_DECLARE_I;
    }
    DeclareOwned {
        header,
        interest_id: interest_id.into(),
        extensions: Maybe::none(),
        body,
    }
}

/// `suffix` as a wire expression's suffix field, which the protocol bounds at a
/// `u16` length. A fixture's key expression is far shorter.
fn suffix_text<const MAX: usize>(suffix: &str) -> Text<'_, MAX> {
    Text::try_from(suffix).expect("test: a fixture's key expression fits the suffix bound")
}

pub fn decl_kexpr(id: u64, keyexpr: &str) -> DeclKexprOwned {
    let keyexpr_wire = Wireexpr {
        body: WireexprVariant::WireexprLocal(WireexprLocal {
            id: 0,
            suffix_len: Maybe::some(keyexpr.len() as u64),
            suffix: Maybe::some(suffix_text(keyexpr)),
        }),
    };
    DeclKexpr {
        id,
        keyexpr: keyexpr_wire,
        ..DeclKexpr::default()
    }
    .try_into_owned_in::<Heap>()
    .unwrap()
}

pub fn decl_subscriber(id: u64, mapping_id: u16, suffix: Option<&str>) -> DeclSubscriberOwned {
    let suffix_len = suffix.map(|s| s.len() as u64);
    let keyexpr = Wireexpr {
        body: WireexprVariant::WireexprLocal(WireexprLocal {
            id: mapping_id,
            suffix_len: suffix_len.into(),
            suffix: suffix.map(suffix_text).into(),
        }),
    };
    DeclSubscriber {
        id,
        keyexpr,
        ..DeclSubscriber::default()
    }
    .try_into_owned_in::<Heap>()
    .unwrap()
}

/// A subscriber `Interest` mirroring a zenoh-pico publisher's write-filter
/// interest (`net/filtering.c` `_z_write_filter_create`): the body carries the
/// `su` (subscribers) and `ke` (keyexpr-present) bits over a literal `keyexpr`,
/// the envelope carries the `c` (CURRENT) and `f` (FUTURE) bits, and the body
/// `ag` (AGGREGATE) bit is set per the caller. wz never SENDS one (a wz publisher
/// puts without a write filter), so this fixture exists only to drive the
/// router's inbound-interest reply path (`RouterForwarder::respond_to_interest`)
/// in tests.
/// The `c` and `f` bits also gate body presence in the wire codec (Interest
/// header 0x20 / 0x40), so setting them keeps the owned form self-consistent with
/// a real decoded interest.
pub fn interest_subscriber(
    interest_id: u64,
    keyexpr: &str,
    current: bool,
    future: bool,
    aggregate: bool,
) -> InterestOwned {
    let mut body = InterestBody::new();
    body.set_su(true);
    body.set_ke(true);
    body.set_ag(aggregate);
    body.keyexpr = Maybe::some(Wireexpr {
        body: WireexprVariant::WireexprLocal(WireexprLocal {
            id: 0,
            suffix_len: Maybe::some(keyexpr.len() as u64),
            suffix: Maybe::some(suffix_text(keyexpr)),
        }),
    });
    let mut interest = Interest::new();
    interest.interest_id = interest_id;
    interest.set_c(current);
    interest.set_f(future);
    interest.header_c_or_f = match (current, future) {
        (true, false) => Some(InterestHeaderCOrF::C { body }),
        (false, true) => Some(InterestHeaderCOrF::F { body }),
        (true, true) => Some(InterestHeaderCOrF::CF { body }),
        (false, false) => None,
    };
    interest.try_into_owned_in::<Heap>().unwrap()
}

pub fn decl_subscriber_nonlocal(
    id: u64,
    mapping_id: u16,
    suffix: Option<&str>,
) -> DeclSubscriberOwned {
    let suffix_len = suffix.map(|s| s.len() as u64);
    let keyexpr = Wireexpr {
        body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
            id: mapping_id,
            suffix_len: suffix_len.into(),
            suffix: suffix.map(suffix_text).into(),
        }),
    };
    DeclSubscriber {
        id,
        keyexpr,
        ..DeclSubscriber::default()
    }
    .try_into_owned_in::<Heap>()
    .unwrap()
}

pub fn undecl_kexpr(id: u64) -> UndeclKexprOwned {
    UndeclKexpr {
        id,
        ..UndeclKexpr::default()
    }
    .try_into_owned_in::<Heap>()
    .expect("undecl_kexpr owns no borrowed data")
}

pub fn undecl_subscriber(id: u64) -> UndeclSubscriberOwned {
    UndeclSubscriber {
        id,
        ..UndeclSubscriber::default()
    }
    .try_into_owned_in::<Heap>()
    .expect("undecl_subscriber owns no borrowed data")
}

pub fn decl_queryable(id: u64, mapping_id: u16, suffix: Option<&str>) -> DeclQueryableOwned {
    let suffix_len = suffix.map(|s| s.len() as u64);
    let keyexpr = Wireexpr {
        body: WireexprVariant::WireexprLocal(WireexprLocal {
            id: mapping_id,
            suffix_len: suffix_len.into(),
            suffix: suffix.map(suffix_text).into(),
        }),
    };
    DeclQueryable {
        id,
        keyexpr,
        ..DeclQueryable::default()
    }
    .try_into_owned_in::<Heap>()
    .unwrap()
}

/// R311y740 (N37) — the `M=0` (`Mapping::Receiver`) twin of
/// [`decl_queryable`]: the mapping id names OUR space, not the peer's. Sibling
/// of [`decl_subscriber_nonlocal`]; see [`decl_token_nonlocal`] for the token
/// plane. A zenoh peer emits this shape for any id WE declared, because
/// `get_best_key` prefers the receiver's own expr id
/// (`dispatcher/resource.rs:625`).
pub fn decl_queryable_nonlocal(
    id: u64,
    mapping_id: u16,
    suffix: Option<&str>,
) -> DeclQueryableOwned {
    let suffix_len = suffix.map(|s| s.len() as u64);
    let keyexpr = Wireexpr {
        body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
            id: mapping_id,
            suffix_len: suffix_len.into(),
            suffix: suffix.map(suffix_text).into(),
        }),
    };
    DeclQueryable {
        id,
        keyexpr,
        ..DeclQueryable::default()
    }
    .try_into_owned_in::<Heap>()
    .unwrap()
}

pub fn undecl_queryable(id: u64) -> UndeclQueryableOwned {
    UndeclQueryable {
        id,
        ..UndeclQueryable::default()
    }
    .try_into_owned_in::<Heap>()
    .expect("undecl_queryable owns no borrowed data")
}

pub fn decl_token(id: u64, mapping_id: u16, suffix: Option<&str>) -> DeclTokenOwned {
    let suffix_len = suffix.map(|s| s.len() as u64);
    let keyexpr = Wireexpr {
        body: WireexprVariant::WireexprLocal(WireexprLocal {
            id: mapping_id,
            suffix_len: suffix_len.into(),
            suffix: suffix.map(suffix_text).into(),
        }),
    };
    DeclToken {
        id,
        keyexpr,
        ..DeclToken::default()
    }
    .try_into_owned_in::<Heap>()
    .unwrap()
}

/// R311y740 (N37) — the `M=0` (`Mapping::Receiver`) twin of [`decl_token`]:
/// the mapping id names OUR space. Sibling of [`decl_subscriber_nonlocal`] /
/// [`decl_queryable_nonlocal`]; the liveliness declarer, subscriber and get
/// planes all ingest `DeclToken`, so one fixture serves the three.
pub fn decl_token_nonlocal(id: u64, mapping_id: u16, suffix: Option<&str>) -> DeclTokenOwned {
    let suffix_len = suffix.map(|s| s.len() as u64);
    let keyexpr = Wireexpr {
        body: WireexprVariant::WireexprNonlocal(WireexprNonlocal {
            id: mapping_id,
            suffix_len: suffix_len.into(),
            suffix: suffix.map(suffix_text).into(),
        }),
    };
    DeclToken {
        id,
        keyexpr,
        ..DeclToken::default()
    }
    .try_into_owned_in::<Heap>()
    .unwrap()
}

pub fn undecl_token(id: u64) -> UndeclTokenOwned {
    UndeclToken {
        id,
        ..UndeclToken::default()
    }
    .try_into_owned_in::<Heap>()
    .expect("undecl_token owns no borrowed data")
}

pub fn declare_envelope_decl_kexpr(d: DeclKexprOwned) -> DeclareOwned {
    envelope(None, DeclareOwnedVariant::CodecZenohDeclKexpr(d))
}

pub fn declare_envelope_undecl_kexpr(u: UndeclKexprOwned) -> DeclareOwned {
    envelope(None, DeclareOwnedVariant::CodecZenohUndeclKexpr(u))
}

pub fn declare_envelope_decl_subscriber(d: DeclSubscriberOwned) -> DeclareOwned {
    envelope(None, DeclareOwnedVariant::CodecZenohDeclSubscriber(d))
}

pub fn declare_envelope_undecl_subscriber(u: UndeclSubscriberOwned) -> DeclareOwned {
    envelope(None, DeclareOwnedVariant::CodecZenohUndeclSubscriber(u))
}

pub fn declare_envelope_decl_queryable(d: DeclQueryableOwned) -> DeclareOwned {
    envelope(None, DeclareOwnedVariant::CodecZenohDeclQueryable(d))
}

pub fn declare_envelope_undecl_queryable(u: UndeclQueryableOwned) -> DeclareOwned {
    envelope(None, DeclareOwnedVariant::CodecZenohUndeclQueryable(u))
}

pub fn declare_envelope_decl_token(d: DeclTokenOwned) -> DeclareOwned {
    envelope(None, DeclareOwnedVariant::CodecZenohDeclToken(d))
}

pub fn declare_envelope_undecl_token(u: UndeclTokenOwned) -> DeclareOwned {
    envelope(None, DeclareOwnedVariant::CodecZenohUndeclToken(u))
}

/// A `Declare(DeclToken)` envelope tagged with an outer `interest_id`
/// — the shape a peer emits when *replying* to a CURRENT liveliness
/// Interest (the solicited-reply form consumed by
/// `LivelinessGetRegistry`). The un-tagged `declare_envelope_decl_token`
/// is the proactive (unsolicited) form with `interest_id = None`.
pub fn declare_envelope_decl_token_with_interest(
    d: DeclTokenOwned,
    interest_id: u64,
) -> DeclareOwned {
    envelope(
        Some(interest_id),
        DeclareOwnedVariant::CodecZenohDeclToken(d),
    )
}

/// A `Declare(DeclFinal)` envelope tagged with an outer `interest_id` —
/// the terminator a peer emits after replying to a CURRENT liveliness
/// Interest (consumed by `LivelinessGetRegistry` to fire `on_final`).
pub fn declare_envelope_decl_final_with_interest(interest_id: u64) -> DeclareOwned {
    envelope(
        Some(interest_id),
        DeclareOwnedVariant::CodecZenohDeclFinal(
            DeclFinal::default()
                .try_into_owned_in::<Heap>()
                .expect("DeclFinal::default owns no borrowed data"),
        ),
    )
}

/// A declaration's body, which a `Declare` envelope carries.
pub trait DeclarationBody {
    /// The envelope's arm that carries this body.
    fn into_variant(self) -> DeclareOwnedVariant<Heap>;
}

macro_rules! declaration_body {
    ($($owned:ty => $arm:ident),* $(,)?) => {
        $(impl DeclarationBody for $owned {
            fn into_variant(self) -> DeclareOwnedVariant<Heap> {
                DeclareOwnedVariant::$arm(self)
            }
        })*
    };
}

declaration_body! {
    DeclKexprOwned => CodecZenohDeclKexpr,
    DeclSubscriberOwned => CodecZenohDeclSubscriber,
    DeclQueryableOwned => CodecZenohDeclQueryable,
    DeclTokenOwned => CodecZenohDeclToken,
    DeclFinalOwned => CodecZenohDeclFinal,
    UndeclKexprOwned => CodecZenohUndeclKexpr,
    UndeclSubscriberOwned => CodecZenohUndeclSubscriber,
    UndeclQueryableOwned => CodecZenohUndeclQueryable,
    UndeclTokenOwned => CodecZenohUndeclToken,
}

/// `body` in a `Declare` envelope as zenoh-pico writes one: no extension chain, answering no
/// interest.
pub fn declare(body: impl DeclarationBody) -> DeclareOwned {
    as_read(envelope(None, body.into_variant()))
}

/// `declare` as a receiver reads it off its link: written and read again, so that each header
/// carries the flags the writer derives from what the message holds, and the fixture is equal to
/// a session's message read back from its bytes.
fn as_read(declare: DeclareOwned) -> DeclareOwned {
    let bytes = declare
        .try_as_borrowed()
        .expect("test: a fixture has a borrowed view")
        .encode_to_vec();
    wz_codecs::lent::Declare::decode(&mut SceCursor::new(&bytes))
        .and_then(|read| read.try_into_owned_in::<Heap>())
        .expect("test: a fixture reads back")
}

/// The `Z` flag of a header: an extension chain follows it.
const FLAG_Z: u8 = 0x80;

/// The header of a z64 extension of id 1: zenoh's `ext_qos` on a `Declare`, and its
/// `QueryableInfo` on a declared queryable.
const EXT_Z64_ID_1: u8 = 0x21;

/// The header of zenoh's keyexpr extension on an undeclaration: id `0x0f`, mandatory, a ZBuf.
const EXT_KEYEXPR: u8 = 0x5f;

fn ext_z64(header: u8, value: u64) -> ExtEntryOwned {
    ExtEntryOwned {
        header,
        body: ExtEntryOwnedVariant::CodecZenohExtZint(ExtZint { value }),
    }
}

/// `declare` as zenoh writes it: its envelope carries the `ext_qos` zenoh stamps on every
/// declaration (`QoSType::DECLARE`: priority Control, congestion control Block, not express,
/// the value `0x08`), which zenoh-pico leaves out.
pub fn stamped(mut declare: DeclareOwned) -> DeclareOwned {
    declare.header |= FLAG_Z;
    declare.extensions = Some(Bounded::one(ext_z64(EXT_Z64_ID_1, 0x08))).into();
    as_read(declare)
}

/// `declare` as a session writes it whose form is `stamped` ([`stamped`]) or not, as zenoh-pico
/// writes it.
pub fn stamped_if(stamped: bool, declare: DeclareOwned) -> DeclareOwned {
    if stamped {
        self::stamped(declare)
    } else {
        declare
    }
}

/// `declare` as an answer to the interest `interest_id`: the envelope's `I` flag and the
/// id, which go together.
pub fn answering(mut declare: DeclareOwned, interest_id: u64) -> DeclareOwned {
    declare.header |= wz_codecs::wire_const::FLAG_N_DECLARE_I;
    declare.interest_id = Some(interest_id).into();
    as_read(declare)
}

/// The close of a run of declarations.
pub fn decl_final() -> DeclFinalOwned {
    DeclFinal::default()
        .try_into_owned_in::<Heap>()
        .expect("DeclFinal::default owns no borrowed data")
}

/// [`decl_queryable`] with its `QueryableInfo`: whether it is `complete`, and its
/// `distance`, packed as zenoh packs them (the completeness in bit 0, the distance from bit 8)
/// and left out when both are the defaults, as zenoh leaves it out.
pub fn decl_queryable_with_info(
    id: u64,
    mapping_id: u16,
    suffix: Option<&str>,
    complete: bool,
    distance: u16,
) -> DeclQueryableOwned {
    let mut queryable = decl_queryable(id, mapping_id, suffix);
    let value = u64::from(complete) | (u64::from(distance) << 8);
    if value != 0 {
        queryable.header |= FLAG_Z;
        queryable.extensions = Some(Bounded::one(ext_z64(EXT_Z64_ID_1, value))).into();
    }
    queryable
}

/// The keyexpr extension an undeclaration names its key by: `[inner header | VLE(id) |
/// suffix]` in a ZBuf, the inner header telling a key of the sender's (`0x02`) and whether a
/// suffix follows (`0x01`).
fn keyexpr_ext(mapping_id: u16, suffix: &str) -> ExtEntryOwned {
    let mut body = vec![0x02 | u8::from(!suffix.is_empty())];
    let mut id = mapping_id;
    while id >= 0x80 {
        body.push((id as u8 & 0x7f) | 0x80);
        id >>= 7;
    }
    body.push(id as u8);
    body.extend_from_slice(suffix.as_bytes());
    ExtEntryOwned {
        header: EXT_KEYEXPR,
        body: ExtEntryOwnedVariant::CodecZenohExtZbuf(ExtZbufOwned {
            value_len: body.len() as u64,
            value: Bounded::from_slice(&body).expect("test: a fixture's key fits a ZBuf"),
        }),
    }
}

/// [`undecl_subscriber`] naming the key it retracts: `mapping_id` (0 for none) and `suffix`.
pub fn undecl_subscriber_naming(id: u64, mapping_id: u16, suffix: &str) -> UndeclSubscriberOwned {
    let mut undeclare = undecl_subscriber(id);
    undeclare.header |= FLAG_Z;
    undeclare.extensions = Some(Bounded::one(keyexpr_ext(mapping_id, suffix))).into();
    undeclare
}

/// [`undecl_queryable`] naming the key it retracts: `mapping_id` (0 for none) and `suffix`.
pub fn undecl_queryable_naming(id: u64, mapping_id: u16, suffix: &str) -> UndeclQueryableOwned {
    let mut undeclare = undecl_queryable(id);
    undeclare.header |= FLAG_Z;
    undeclare.extensions = Some(Bounded::one(keyexpr_ext(mapping_id, suffix))).into();
    undeclare
}

/// [`undecl_token`] naming the key it retracts: `mapping_id` (0 for none) and `suffix`. A
/// router retracts a token it relays by its key alone, with id 0.
pub fn undecl_token_naming(id: u64, mapping_id: u16, suffix: &str) -> UndeclTokenOwned {
    let mut undeclare = undecl_token(id);
    undeclare.header |= FLAG_Z;
    undeclare.extensions = Some(Bounded::one(keyexpr_ext(mapping_id, suffix))).into();
    undeclare
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(declare: DeclareOwned) -> Vec<u8> {
        declare
            .try_as_borrowed()
            .expect("a fixture has a borrowed view")
            .encode_to_vec()
    }

    fn expected(body: &[u8], text: &str) -> Vec<u8> {
        let mut bytes = vec![wz_codecs::wire_const::N_MID_DECLARE];
        bytes.extend_from_slice(body);
        bytes.extend_from_slice(text.as_bytes());
        bytes
    }

    /// A declaration of a key of the receiver's table is written as zenoh-pico writes it
    /// (`vendor/zenoh-pico/src/protocol/codec/declarations.c` @
    /// `z_result_t _z_declaration_encode(`): the `M` flag clear, the `N` flag for a suffix, the id
    /// and the mapping as VLEs. Turned red by a fixture that sets the
    /// `M` flag on a key of the receiver's, or writes the mapping in other bytes.
    #[test]
    fn a_declaration_on_the_receivers_key_is_written_as_zenoh_pico_writes_it() {
        let cases = [
            (
                declare(decl_subscriber_nonlocal(5, 7, None)),
                expected(&[0x02, 0x05, 0x07], ""),
            ),
            (
                declare(decl_subscriber_nonlocal(5, 7, Some("abc"))),
                expected(&[0x22, 0x05, 0x07, 0x03], "abc"),
            ),
            (
                declare(decl_subscriber_nonlocal(5, 200, None)),
                expected(&[0x02, 0x05, 0xC8, 0x01], ""),
            ),
            (
                declare(decl_queryable_nonlocal(9, 7, None)),
                expected(&[0x04, 0x09, 0x07], ""),
            ),
            (
                declare(decl_queryable_nonlocal(9, 7, Some("abc"))),
                expected(&[0x24, 0x09, 0x07, 0x03], "abc"),
            ),
            (
                declare(decl_queryable_nonlocal(9, 200, None)),
                expected(&[0x04, 0x09, 0xC8, 0x01], ""),
            ),
            (
                declare(decl_token_nonlocal(11, 7, None)),
                expected(&[0x06, 0x0B, 0x07], ""),
            ),
            (
                declare(decl_token_nonlocal(11, 7, Some("abc"))),
                expected(&[0x26, 0x0B, 0x07, 0x03], "abc"),
            ),
            (
                declare(decl_token_nonlocal(11, 200, None)),
                expected(&[0x06, 0x0B, 0xC8, 0x01], ""),
            ),
        ];
        for (declaration, expected) in cases {
            assert_eq!(bytes(declaration), expected);
        }
    }
}
