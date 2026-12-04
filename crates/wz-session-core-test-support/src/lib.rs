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

use wz_codecs::declare::DeclareOwnedVariant;
use wz_codecs::interest::InterestHeaderCOrF;
use wz_codecs::lent::{
    DeclFinal, DeclKexpr, DeclQueryable, DeclSubscriber, DeclToken, Interest, InterestBody,
    UndeclKexpr, UndeclQueryable, UndeclSubscriber, UndeclToken, Wireexpr, WireexprLocal,
    WireexprNonlocal, WireexprVariant,
};
use wz_codecs::{Heap, Maybe, Text};

// The fixtures are owned on the heap, the profile the registries under test
// hold a decoded message in on every build that compiles them.
type DeclKexprOwned = wz_codecs::decl_kexpr::DeclKexprOwned<Heap>;
type DeclQueryableOwned = wz_codecs::decl_queryable::DeclQueryableOwned<Heap>;
type DeclSubscriberOwned = wz_codecs::decl_subscriber::DeclSubscriberOwned<Heap>;
type DeclTokenOwned = wz_codecs::decl_token::DeclTokenOwned<Heap>;
type DeclareOwned = wz_codecs::declare::DeclareOwned<Heap>;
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
