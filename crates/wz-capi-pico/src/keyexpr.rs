// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `z_view_keyexpr_*` + `z_keyexpr_as_view_string` — the keyexpr view type.
//!
//! pico `z_view_keyexpr_t` is a VIEW: it aliases the caller's `const char*`
//! (no allocation, no drop). Round 1 reproduces that borrow: the view stores
//! `{ start, len }` into the caller's NUL-terminated string, which the caller
//! must keep alive while the keyexpr is used (the pico contract). `z_put` /
//! `z_declare_*` read the borrowed UTF-8 back via `keyexpr_str`.

use core::ffi::{c_char, c_void};

use wz_capi_port::{HeldKey, KeyAsk, KeyHold, KeyNotHeld, Retraction, SessionKeys, WireKey};
use wz_session_core::keyexpr_canon::{
    canon_status, canonize_parts_as, CanonBytes, KeyexprCanonError, KeyexprDialect, PartsForm,
    PartsRefusal,
};
use wz_session_core::link_restriction::{LinkRestriction, RowLinks};
use wz_session_core::policy::KeyexprCanonicalOnly;
use wz_session_core::policy_binding::PolicyValue;
use wz_session_core::session_tables::KeyexprFacts;
use wz_session_core::WhatAmI;

use crate::abi::{
    c_str_len, view_bytes, z_loaned_keyexpr_t, z_loaned_string_t, z_moved_keyexpr_t,
    z_owned_keyexpr_t, z_view_keyexpr_t, z_view_string_t,
};
use crate::door_links::DoorLinks;
use crate::ffi::{guard_val, guarded};
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_GENERIC, Z_ERR_KEYEXPR_DECLARED_ON_ANOTHER_SESSION, Z_ERR_NULL,
    Z_ERR_SESSION_CLOSED, Z_ERR_TRANSPORT_TX_FAILED, Z_OK,
};
use crate::session::{engine_held, engine_ref, session_handle, z_loaned_session_t, Engine};

/// The text a loaned key holds, at its slots 0/1 (see [`z_loaned_keyexpr_t`]), or `None` for null
/// and for a key that holds no text. It is read as it lies: every constructor read a view's text
/// as UTF-8 where it made the view, and the text of a key an object keeps was a `str` when it was
/// kept. Its form is not judged either: a key is made in canon form by a checked constructor, and
/// one an unchecked constructor made is its caller's to answer for.
///
/// # Safety
/// `ke` must be null or a live `z_loaned_keyexpr_t` a door of this crate made, a view's text
/// unchanged since (the view's contract).
#[inline(never)]
pub(crate) unsafe fn keyexpr_str<'a>(ke: *const z_loaned_keyexpr_t) -> Option<&'a str> {
    if ke.is_null() {
        return None;
    }
    let bytes = view_bytes((*ke)._start, (*ke)._len)?;
    // SAFETY: the caller's: a `str` where the key was made, unchanged while the key is lent.
    Some(unsafe { core::str::from_utf8_unchecked(bytes) })
}

/// The text of the key a door is handed ([`keyexpr_str`]), or the code the door refuses it with:
/// `Z_ERR_NULL` for a null pointer and `Z_EINVAL` for a key of no text, as a key expression is
/// never empty.
///
/// # Safety
/// As [`keyexpr_str`].
pub(crate) unsafe fn key_of<'a>(ke: *const z_loaned_keyexpr_t) -> Result<&'a str, ZResult> {
    // SAFETY: the caller's.
    unsafe { keyexpr_str(ke) }.ok_or_else(|| crate::abi::vacant_code(ke, Z_EINVAL))
}

// A door sends the text a key holds and judges no form, so a build that states the policy off has
// no body that would keep such a text: it is refused here by name, and not read as on.
const _: () = assert!(
    <KeyexprCanonicalOnly as PolicyValue>::DEFAULT.is_on(),
    "keyexpr-canonical-only is off: a key is made only of a text in canon form, so state it on or \
     leave it unstated"
);

/// The owner an entity's declaration states of the loan of its key, which its session writes into
/// its row's own words: the engine of `engine`'s session, named by its address and holding no
/// count of it: a publisher and a querier lend their key past the engine, whose memory they keep,
/// so what takes a hold of the engine by the loan asks whether it stands
/// ([`DeclaredKeyexpr::standing_engine`]). The session writes the rest as it puts the row
/// ([`KeyLoan`](wz_session_core::session_tables::KeyLoan)), in the one form of a key this crate keeps
/// ([`DeclaredKeyexpr`]): the key's text where the row keeps it and the declaration the row holds
/// that the key begins with, so a key made of the loan reads all of it where it lies, as it reads
/// a key the program owns, and no door asks the engine for the row the words lie in. The words are
/// never let go of as a key: the hold of the declaration and the text are the row's, which go with
/// it.
pub(crate) fn row_owner(engine: &crate::session::EngineHold) -> *const () {
    // SAFETY: a holder is one address (the assertion beside `DeclaredKeyexpr`), copied here as the
    // word it is: it counts nothing and is never dropped as a holder.
    unsafe { core::mem::transmute_copy(engine) }
}

/// The key `ke` lends, in the one form of a key this crate keeps ([`DeclaredKeyexpr`]): a key the
/// program owns, or an entity's, lent in its row's words ([`row_owner`]). `None` for a
/// view, whose slot 3 is null, and for a key of no session, which is lent as one and holds no
/// declaration.
///
/// # Safety
/// `ke` must be a live `z_loaned_keyexpr_t` pointer (or null).
pub(crate) unsafe fn declared_of<'a>(ke: *const z_loaned_keyexpr_t) -> Option<&'a DeclaredKeyexpr> {
    // SAFETY: the caller's: null or live.
    unsafe { ke.as_ref() }.and_then(|ke| unsafe { declared_in(ke) })
}

/// [`declared_of`] of a loan that is there, which a door that has read the key's text holds.
///
/// # Safety
/// `ke` is a loan a door of this crate made.
unsafe fn declared_in(ke: &z_loaned_keyexpr_t) -> Option<&DeclaredKeyexpr> {
    if ke._state.is_null() {
        return None;
    }
    // SAFETY: a loan whose slot 3 names an engine is the first four words of a key's five, live
    // while the loan is (the caller's).
    Some(unsafe { &*core::ptr::from_ref(ke).cast::<DeclaredKeyexpr>() })
}

/// How `ke` goes on `shared`'s wire: its own declaration's id and the rest of
/// the key when the declaration is this session's, the literal otherwise.
///
/// pico `_z_declared_keyexpr_alias_to_wire`
/// (`vendor/zenoh-pico/src/session/keyexpr.c`), which every message that names
/// a caller's key goes through. Every caller has read the key's text first
/// ([`keyexpr_str`]), which refuses a null or non-UTF-8 key, so neither the text nor the
/// pointer is read again here: only the declaration is.
///
/// The wire key holds nothing: a message sent once records nothing, and an entity the session
/// records holds the declaration in the session's own count from its record on. The rest of the
/// key is named by its length, read against the key's text that goes with it
/// ([`WireKey::names_in`]).
///
/// # Safety
/// `ke` is a loan a door of this crate made.
#[inline]
pub(crate) unsafe fn wire_key_of(ke: &z_loaned_keyexpr_t, shared: &Engine) -> WireKey {
    // SAFETY: the caller's.
    unsafe { wire_key_on(ke, shared, RowLinks::ANY) }
}

/// [`wire_key_of`] for a key that goes to the links of `links` alone (an entity announced on the
/// caller's key, declared on a set): named by a declaration told to every link of the set, as
/// well as by one on no set.
///
/// Out of line: a put or a delete, a get and a subscriber's announce each name the caller's key
/// here, and each copy inlined carried the read of every kind of loan.
///
/// # Safety
/// `ke` is a loan a door of this crate made.
#[inline(never)]
pub(crate) unsafe fn wire_key_on(
    ke: &z_loaned_keyexpr_t,
    shared: &Engine,
    links: RowLinks,
) -> WireKey {
    // SAFETY: the caller's.
    match unsafe { declared_in(ke) } {
        Some(key) => key.wire_on(key.literal().len(), shared, links),
        None => WireKey::literal(),
    }
}

/// Give a key's hold of its declaration back to `engine`, the engine the key holds, once: at the
/// row's count, or to the session when it is the last, as pico's refcount retracts the
/// declaration with its last holder
/// (`vendor/zenoh-pico/src/session/keyexpr.c` @ `void _z_keyexpr_wire_declaration_clear(`). A hold
/// with no engine went with its session. What a retraction it made came to.
fn give_back(hold: KeyHold, engine: Option<&Engine>) -> Retraction {
    match engine {
        Some(engine) => hold.release(engine),
        None => {
            hold.outlived_its_session();
            Retraction::Retracted
        }
    }
}

/// The code a key's undeclaration answers for what its retraction came to. One no link took is
/// zenoh-pico's failed send (`vendor/zenoh-pico/src/net/primitives.c` @
/// `ret = _Z_ERR_TRANSPORT_TX_FAILED;`), and one the session's close came before is answered as an
/// entity's is. On a session whose close was `over` as the call was made there is nothing to
/// retract, which is `Z_OK` as zenoh-pico's is there (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `_z_session_rc_t session_rc = _z_session_weak_upgrade_if_open(&declaration->_session);`), where
/// an entity's undeclaration is refused; and so is one of a declaration that went before.
fn undeclare_code(came_to: Retraction, over: bool) -> ZResult {
    match came_to {
        Retraction::Unsent => Z_ERR_TRANSPORT_TX_FAILED,
        Retraction::Closed if !over => Z_ERR_SESSION_CLOSED,
        Retraction::Closed | Retraction::Retracted | Retraction::Unknown => Z_OK,
    }
}

/// How many bytes of a key the declaration whose row lies at `at` covers — pico's
/// `_prefix_len` —: its row's key's length, read at the row; `0` for none.
fn covers_at(at: Option<core::ptr::NonNull<KeyexprFacts>>) -> usize {
    // SAFETY: where a key says its declaration's row lies is the row of the declaration it holds,
    // or its entity's row holds, of a session of this build's engine type, which lies where it is
    // while the key is lent, in memory the key's engine keeps.
    at.map_or(0, |at| unsafe { Engine::key_covers(at) })
}

/// The code a key the session kept no room for is refused with, as zenoh-pico refuses what its heap
/// cannot hold; `None` for a closed session, whose object keeps a copy of its own as it keeps
/// nothing more.
fn refusal_of(why: KeyNotHeld) -> Option<ZResult> {
    match why {
        // A key past the bound is one the arena has no room for, as a key past pico's heap is.
        KeyNotHeld::TooLong | KeyNotHeld::NoRoom => Some(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY),
        KeyNotHeld::Closed => None,
    }
}

/// A key the program owns, laid out over the first five words of its `z_owned_keyexpr_t`, and kept
/// by an object that keeps a key of its own: the OWNED literal plus the declaration that covers a
/// prefix of it, if any, as zenoh-pico's `_z_declared_keyexpr_t` is (`{ _declaration, _inner }`).
/// An entity the session records keeps none: the record keeps its key.
///
/// Owned, not borrowed, and that is the difference between this and the view type. pico's
/// `z_declare_keyexpr` produces a value that outlives the string the caller built it from —
/// upstream's `z_put.c` declares from `argv`-backed storage and keeps the owned keyexpr past it —
/// so a borrow here would be a dangling read waiting for a caller that frees first.
///
/// It is its words, as pico's key is its own 48 bytes, and holds no pointer to itself, so a program
/// that copies the struct moves the key whole. The struct's sixth word is no part of the key: it
/// says that the struct is a key of the program's own ([`OWN_KEY`]), written with every key put in
/// one ([`owned_keyexpr_at`]), and an entity's row lends its key in five words alone
/// ([`KEY_LOAN_WORDS`](wz_session_core::session_tables::KEY_LOAN_WORDS)):
///
/// | word | holds |
/// |------|-------|
/// | 0, 1 | the text, start and length ([`HeldKey`]): the declaration's row's key for a key it covers whole, else a block of the session's key arena or a copy of its own |
/// | 2    | where the declaration's row lies, null for none |
/// | 3    | the engine the text lies in, null for a copy of its own |
/// | 4    | the row of the declaration, none for a hold that holds nothing |
///
/// How many bytes of the key the declaration covers is its row's key's length, read at its row
/// ([`covers_at`]), and no word of the key's.
///
/// A loan of it is the key itself ([`declared_of`]): slots 0 to 3 are the loan's, and slot 3, the
/// engine, is what tells it from a view (null). An entity's key is lent in the same five words, in
/// its row, which the session writes with the engine its declaration states ([`row_owner`]), so
/// every loan that names an engine is read as one form.
#[repr(C)]
pub(crate) struct DeclaredKeyexpr {
    text: HeldKey,
    declared: Option<core::ptr::NonNull<KeyexprFacts>>,
    engine: Option<crate::session::EngineHold>,
    row: Option<wz_session_core::session_tables::KeyexprHandle>,
}

// A program's owned struct is the key's five words and one word past them, the second of its
// `_pad`, which holds nothing of the key and is written with it ([`owned_keyexpr_at`]).
const _: () = assert!(
    core::mem::size_of::<z_owned_keyexpr_t>() == core::mem::size_of::<[usize; 6]>()
        && core::mem::align_of::<z_owned_keyexpr_t>() == core::mem::align_of::<usize>()
        && core::mem::offset_of!(z_owned_keyexpr_t, _pad) == core::mem::size_of::<[usize; 4]>()
        && core::mem::size_of::<DeclaredKeyexpr>() == core::mem::size_of::<[usize; 5]>()
        && core::mem::offset_of!(DeclaredKeyexpr, text)
            == core::mem::offset_of!(z_owned_keyexpr_t, _start)
        && core::mem::size_of::<HeldKey>() == core::mem::size_of::<[usize; 2]>()
        && core::mem::offset_of!(DeclaredKeyexpr, declared)
            == core::mem::offset_of!(z_owned_keyexpr_t, _handle)
        && core::mem::offset_of!(DeclaredKeyexpr, engine)
            == core::mem::offset_of!(z_owned_keyexpr_t, _state)
        && core::mem::size_of::<Option<crate::session::EngineHold>>()
            == core::mem::size_of::<usize>()
        && core::mem::size_of::<z_loaned_keyexpr_t>() == core::mem::size_of::<[usize; 4]>()
        && core::mem::size_of::<DeclaredKeyexpr>()
            == core::mem::size_of::<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>()
        && core::mem::align_of::<DeclaredKeyexpr>() <= core::mem::align_of::<usize>()
        // Each slot where the session's loan of an entity's key puts it
        // (`wz_session_core::session_tables::KeyLoan`).
        && core::mem::offset_of!(DeclaredKeyexpr, declared) == core::mem::size_of::<[usize; 2]>()
        && core::mem::offset_of!(DeclaredKeyexpr, engine) == core::mem::size_of::<[usize; 3]>()
        && core::mem::offset_of!(DeclaredKeyexpr, row) == core::mem::size_of::<[usize; 4]>()
);

impl DeclaredKeyexpr {
    /// `literal` as an object of `engine`'s session keeps it, holding `held`, the hold of the
    /// declaration it begins with, from here on: the declaration's own key, read at its row, for a
    /// key the declaration covers whole, whose hold keeps the row and with it the text standing;
    /// the text kept for the key itself otherwise. A refused text gives the hold
    /// back. The one place a key that can hold a declaration is given its text.
    #[inline(never)]
    fn keeping(
        engine: Option<&crate::session::EngineHold>,
        held: KeyHold,
        literal: &str,
    ) -> Result<Self, ZResult> {
        let (text, engine) = match (held.row_address(), engine) {
            (Some(at), Some(engine)) if covers_at(Some(at)) == literal.len() => {
                // SAFETY: a hold names where its row lies, in a session of this build's engine
                // type which `engine` keeps; the key made here keeps that hold and the engine with
                // the text, and never hands the text to an arena or frees it
                // (`Self::reads_its_row`).
                let text = unsafe { HeldKey::at_row(Engine::key_held(at)) };
                (text, Some(engine.clone()))
            }
            _ => {
                // A block of the session's key arena, which a key of the same text anywhere in the
                // session shares, refused as [`refusal_of`] answers why the arena kept none; a copy
                // of its own for a key of no session, and of a closed session, which keeps nothing
                // more, refused as zenoh-pico refuses what its heap cannot hold.
                let arena = match engine.map(|engine| {
                    SessionKeys::key(
                        crate::session::EngineHold::as_ref(engine),
                        KeyAsk::Hold(literal),
                    )
                }) {
                    Some(Ok(Some(key))) => Some(Ok(key)),
                    Some(Err(why)) => refusal_of(why).map(Err),
                    _ => None,
                };
                let kept = match arena {
                    Some(key) => key.map(|key| (key, engine.cloned())),
                    None => HeldKey::own(literal)
                        .map(|key| (key, None))
                        .ok_or(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY),
                };
                match kept {
                    Ok(text) => text,
                    Err(code) => {
                        give_back(held, engine.map(|engine| &**engine));
                        return Err(code);
                    }
                }
            }
        };
        let (row, declared) = held.into_parts();
        Ok(Self {
            text,
            declared,
            engine,
            row,
        })
    }

    /// Whether the key's text is its declaration's row's key ([`Self::keeping`]), which goes with
    /// the row and is let go of by no one here: a key its declaration covers whole, whose hold
    /// names the row.
    fn reads_its_row(&self) -> bool {
        self.row.is_some() && self.covers() == self.text.as_str().len()
    }

    /// `literal` kept with what `from` lends ([`Self::keeping`]): its engine, and one more hold of
    /// the declaration it begins with while `literal` still begins with the bytes it covers
    /// ([`Self::take`]); a copy of its own, holding nothing, for no key (a view). Refused as the
    /// hold and the text are.
    ///
    /// Out of line: the one body of a copy and an extension of every kind of loan, a key the
    /// program owns and an entity's alike, so the hold's share is reached from one place.
    #[inline(never)]
    pub(crate) fn made_of(from: Option<&Self>, literal: &str) -> Result<Self, ZResult> {
        let Some(from) = from else {
            return Self::keeping(None, KeyHold::NONE, literal);
        };
        // A loan of an entity's key kept past its session names an engine that went, whose rows
        // are read no more: it is its text alone.
        let engine = from.standing_engine();
        let held = if engine.is_some() && from.begins(literal) {
            from.take()?
        } else {
            KeyHold::NONE
        };
        Self::keeping(engine.as_ref(), held, literal)
    }

    /// The engine this key names, held, while it stands: a key the program owns counts it, and the
    /// loan of an entity's key names it past its last holder ([`row_owner`]).
    fn standing_engine(&self) -> Option<crate::session::EngineHold> {
        self.engine
            .as_ref()
            .and_then(crate::session::EngineHold::standing)
    }

    /// Whether `literal` begins with the bytes of this key its declaration covers, as a key made
    /// of this one must to be named by the same declaration.
    fn begins(&self, literal: &str) -> bool {
        let covers = self.covers();
        let head = literal.as_bytes().get(..covers);
        head.is_some() && head == self.literal().as_bytes().get(..covers)
    }

    /// One more hold of this key's declaration, for a key made of it, taken at its row's count
    /// ([`KeyexprCount::retain`](wz_session_core::session_tables::KeyexprCount::retain)):
    /// refused with pico's code for a count past its bound
    /// (`vendor/zenoh-pico/src/collections/refcount.c` @ `_Z_ERROR_RETURN(_Z_ERR_OVERFLOW);`) when
    /// the count holds as many holders as it can, as a copy that held nothing would name a
    /// declaration its last counted holder's going retracts; a copy of a declaration no longer held
    /// (the close took it) holds nothing, and so does one of a key that holds no declaration or no
    /// engine. This key's hold is its own still, an entity's its row's, and is given back by no one
    /// here.
    fn take(&self) -> Result<KeyHold, ZResult> {
        use wz_session_core::session_tables::RowHoldRefused;

        let (Some(row), Some(at), true) = (self.row, self.row_address(), self.engine.is_some())
        else {
            return Ok(KeyHold::NONE);
        };
        // SAFETY: the pointer is to the row this key holds, or its entity's row holds, where it
        // lies while the key is lent, in tables the key's engine keeps. The declaration may have
        // been retracted since (the close took it), so the count alone is read.
        match unsafe { KeyexprFacts::count_at(at) }.retain(row) {
            // SAFETY: the hold just taken is of the row at `at`, which the engine keeps where it is.
            Ok(()) => Ok(unsafe { KeyHold::taken(row, at) }),
            Err(RowHoldRefused::Full) => Err(crate::result::Z_ERR_OVERFLOW),
            Err(RowHoldRefused::Released) => Ok(KeyHold::NONE),
        }
    }

    /// The literal key.
    pub(crate) fn literal(&self) -> &str {
        self.text.as_str()
    }

    /// Where the row of the declaration that covers a prefix of the key lies, which the session's
    /// table keeps in place, `None` for none: slot 2 of the key's loan.
    pub(crate) fn row_address(&self) -> Option<core::ptr::NonNull<KeyexprFacts>> {
        self.declared
    }

    /// How many bytes of the key its declaration covers — pico's `_prefix_len` —, `0` for none
    /// ([`covers_at`]).
    fn covers(&self) -> usize {
        covers_at(self.row_address())
    }

    /// The facts of the declaration the key holds, read at its row, its count among them: `None`
    /// for a key that holds none, or whose hold holds nothing.
    pub(crate) fn facts(&self) -> Option<&KeyexprFacts> {
        // SAFETY: the pointer is to the row this key holds, which stands while the key holds it,
        // in tables the key's engine keeps where they are.
        self.row_address().map(|at| unsafe { at.as_ref() })
    }

    /// Another key sharing this one's literal and declaration — pico
    /// `_z_declared_keyexpr_copy`, which clones the refcount; refused, making nothing, as the
    /// literal's share is, or when the declaration's count holds as many holders as it can
    /// ([`Self::take`]): this key extended by nothing ([`Self::made_of`]).
    pub(crate) fn share(&self) -> Result<Self, ZResult> {
        Self::made_of(Some(self), self.literal())
    }

    /// The set of links the key's declaration was told to ([`Self::declare_on`]), every link for
    /// one on no set; `None` for a key that holds no declaration. The set is kept wherever
    /// `switch-doors` is built: the cooperative engine keeps sets in the session core's rows
    /// (`link-sets`). Read by the door of `keyexpr-on-links` alone.
    #[cfg(feature = "keyexpr-on-links")]
    pub(crate) fn link_set(&self) -> Option<LinkRestriction> {
        let _engine = self.standing_engine()?;
        self.facts().map(|facts| facts.links().restriction())
    }

    /// Whether the key declares a prefix of itself on `shared`, by ADDRESS, whether or not its
    /// hold holds anything still.
    fn declared_on(&self, shared: &Engine) -> bool {
        self.row_address().is_some()
            && self.engine.as_ref().is_some_and(|engine| {
                core::ptr::addr_eq(
                    crate::session::EngineHold::as_ptr(engine),
                    shared as *const Engine,
                )
            })
    }

    /// Whether the key's declaration on `shared` covers all of it, as zenoh-pico's
    /// `_z_declared_keyexpr_is_fully_optimized` reads a key: a declaration made of it shares that
    /// declaration and sends nothing.
    pub(crate) fn declared_whole_on(&self, shared: &Engine) -> bool {
        self.declared_on(shared) && self.covers() == self.literal().len()
    }

    /// This key's declaration on `engine` as a declaration names the caller's
    /// (`KeyStated`'s `held`): its id, its row and how many bytes of the key it
    /// covers; `None` as [`Self::declared_for`] answers none. The key holds it through the call,
    /// so the engine takes no hold of it for the request.
    pub(crate) fn held_on(
        &self,
        engine: &Engine,
        links: RowLinks,
    ) -> Option<wz_capi_port::HeldDeclaration> {
        self.declared_for(engine, links)
            .map(|facts| wz_capi_port::HeldDeclaration {
                declaration: wz_session_core::session_tables::KeyexprRef {
                    id: facts.id(),
                    row: self.row,
                },
                prefix_len: self.covers(),
            })
    }

    /// The facts of the declaration this key names itself by on `shared`, read at its count:
    /// `None` when the key holds no declaration on that session, by ADDRESS, or was told to a set
    /// that leaves out a link of `links`, the links the key goes to, whose peer would meet an id it
    /// was never told.
    fn declared_for(&self, shared: &Engine, links: RowLinks) -> Option<&KeyexprFacts> {
        if !self.declared_on(shared) {
            return None;
        }
        self.facts().filter(|facts| facts.links().covers(links))
    }

    /// pico `_z_declared_keyexpr_alias_to_wire`: the declaration's id and the remainder of a key
    /// of `len` bytes that begins with this one's covered bytes, when the declaration names it on
    /// `shared` to the links of `links` ([`Self::declared_for`]); the literal otherwise.
    ///
    /// It holds nothing, and reads no row, takes no lock of the session and reads the text for no
    /// boundary: the id and the length are the declaration's own, which no retraction changes, and
    /// the remainder is named by its length, read against the key's text that goes with it
    /// ([`WireKey::names_in`]).
    fn wire_on(&self, len: usize, shared: &Engine, links: RowLinks) -> WireKey {
        // What the key covers is read at the row only of a key this session, which stands, declared.
        let named = self
            .declared_for(shared, links)
            .and_then(|facts| Some((facts, len.checked_sub(self.covers())?)));
        match named {
            Some((facts, rest)) => WireKey::aliased_tail(facts.id(), rest).at_row(self.row),
            None => WireKey::literal(),
        }
    }

    /// How this key goes on `shared`'s wire ([`Self::wire_on`]): what [`wire_key_of`] names
    /// for its loan.
    #[cfg(all(test, feature = "peer", feature = "link-tcp"))]
    pub(crate) fn wire(&self, shared: &Engine) -> WireKey {
        self.wire_on(self.literal().len(), shared, RowLinks::ANY)
    }

    /// Whether the key's text is a block of its session's key arena.
    #[cfg(test)]
    fn is_session(&self) -> bool {
        self.engine.is_some()
    }

    /// pico `_z_declared_keyexpr_declare`: a key whose declaration covers ALL
    /// of it on `shared`, sharing the caller's when it already does: [`Self::declare_on`] for no
    /// set, which the tests declare by.
    #[cfg(all(test, feature = "peer", feature = "link-tcp"))]
    pub(crate) fn declare(
        shared: &crate::session::EngineHold,
        literal: &str,
        existing: Option<&DeclaredKeyexpr>,
    ) -> Result<Self, ZResult> {
        Self::declare_on(shared, literal, existing, LinkRestriction::Any)
    }

    /// [`Self::declare`] told to the links of `links` alone: a declaration apart from one of the
    /// same key on other links or on none, which the caller's is shared for only when it was told
    /// to the same set.
    pub(crate) fn declare_on(
        shared: &crate::session::EngineHold,
        literal: &str,
        existing: Option<&DeclaredKeyexpr>,
        links: LinkRestriction,
    ) -> Result<Self, ZResult> {
        let kept = RowLinks::keeping(links);
        // Already declared whole on THIS session: share it (pico's
        // `_z_declared_keyexpr_is_fully_optimized` arm).
        if let Some(existing) = existing {
            if existing.declared_on(crate::session::EngineHold::as_ref(shared))
                && existing.covers() == literal.len()
                && existing.facts().is_some_and(|facts| facts.links() == kept)
            {
                return existing.share();
            }
        }
        // The declaration, its hold kept by the key from here on: none for an empty key (pico's
        // `_z_keyexpr_declare_prefix`); a refused one sent nothing and answers pico's code for its
        // cause.
        let held = if literal.is_empty() {
            KeyHold::NONE
        } else {
            shared
                .acquire_keyexpr_on(literal, links)
                .map_err(|refused| {
                    crate::refusal::refusal_code(refused, crate::refusal::Door::Keyexpr)
                })?
        };
        Self::keeping(Some(shared), held, literal)
    }
}

impl Drop for DeclaredKeyexpr {
    // The hold goes back before the text, and both before the engine they lie in is let go of,
    // which the field's own drop does after this.
    fn drop(&mut self) {
        // SAFETY: the key is let go of once, here, and the engine it holds stands for the call.
        let _ = unsafe { self.let_go(self.engine.as_deref()) };
    }
}

impl DeclaredKeyexpr {
    /// Let go of the key as its drop does, answering what its undeclaration answers
    /// ([`undeclare_code`]).
    fn undeclare(self) -> ZResult {
        let mut key = core::mem::ManuallyDrop::new(self);
        // Read first: a close that ends while the key is let go of is one the call was beside.
        let over = key.engine.as_deref().is_some_and(Engine::close_is_over);
        // SAFETY: the key is let go of once, here, its own drop never run, and the engine it holds
        // stands until it is dropped below.
        let came_to = unsafe { key.let_go(key.engine.as_deref()) };
        let code = undeclare_code(came_to, over);
        let told = key
            .engine
            .as_deref()
            .map_or(code, |engine| crate::session::undeclared(engine, code));
        drop(key.engine.take());
        told
    }

    /// Give back the hold of the declaration and the text the key keeps, to `engine`, the engine
    /// of the session it was made on, or to no session for a copy of its own. What a retraction it
    /// made came to.
    ///
    /// # Safety
    /// Called once, with the key read no more after; `engine` is the engine the key was made on,
    /// standing for the call, `None` for a key made on none.
    // Out of line: every drop of a declared key reaches it, and each copy inlined would carry the
    // release of the hold and of the text.
    #[inline(never)]
    unsafe fn let_go(&self, engine: Option<&Engine>) -> Retraction {
        let at_row = self.reads_its_row();
        // SAFETY: the parts are the hold this key keeps apart, given back here once, and the engine
        // it was taken of stands for the call, held by the caller.
        let came_to = give_back(
            unsafe { KeyHold::from_parts(self.row, self.row_address()) },
            engine,
        );
        if !at_row {
            // SAFETY: the text is taken here, once, and the field is not read again; with no engine
            // it is a copy of its own (`Self::keeping`).
            unsafe { release_text(core::ptr::read(&self.text), engine) }
        }
        came_to
    }
}

/// Give back `text`, a key's text that is not its declaration's row's key, to `engine`, the engine
/// of the session it was kept on, or free it as a copy of its own with none.
///
/// # Safety
/// Called once for the text, read no more after; `engine` is the engine it was kept on, standing
/// for the call, `None` for a copy of its own.
unsafe fn release_text(text: HeldKey, engine: Option<&Engine>) {
    match engine {
        Some(engine) => {
            let _ = SessionKeys::key(engine, KeyAsk::Release(text));
        }
        // SAFETY: the caller's: a copy of its own, freed here once.
        None => unsafe { text.free_own() },
    }
}

/// The text of a key that lies in a place of its session's own (what an advanced publisher's cache
/// names its samples with), which reaches its engine without counting it, as everything in those
/// places does: the place is retired before the engine goes (invariant I12 of
/// docs/design/own-kernel.md), and the text goes back to the engine it reaches as it goes. A share
/// of the key's block of its session's key arena that holds none of its declaration, or a copy of
/// its own for a key of no open session.
#[cfg(feature = "advanced")]
pub(crate) struct PlacedKey {
    text: HeldKey,
    engine: Option<crate::session::EngineUnder>,
}

#[cfg(feature = "advanced")]
impl PlacedKey {
    /// The text of `key`, placed, or an empty text of its own for none: refused, making nothing,
    /// as a key's share of its session's arena is ([`DeclaredKeyexpr::keeping`]).
    ///
    /// # Safety
    /// The text lies in a place of `key`'s engine's session's own from here on, which its owner
    /// gives back, or the engine's last holder retires, before the engine goes.
    pub(crate) unsafe fn of(key: Option<&DeclaredKeyexpr>) -> Result<Self, ZResult> {
        let made = DeclaredKeyexpr::keeping(
            key.and_then(|key| key.engine.as_ref()),
            KeyHold::NONE,
            key.map_or("", DeclaredKeyexpr::literal),
        )?;
        let mut made = core::mem::ManuallyDrop::new(made);
        // SAFETY: the caller's.
        let engine = made
            .engine
            .take()
            .map(|hold| unsafe { crate::session::under(&hold) });
        // SAFETY: a key kept with no declaration keeps its text alone, taken here once from a key
        // whose drop never runs.
        let text = unsafe { core::ptr::read(&made.text) };
        Ok(Self { text, engine })
    }

    /// The key's text.
    pub(crate) fn literal(&self) -> &str {
        self.text.as_str()
    }
}

#[cfg(feature = "advanced")]
impl Drop for PlacedKey {
    fn drop(&mut self) {
        // SAFETY: the text is given back once, here, to the engine it was kept on, which stands
        // while its place does (`Self::of`), and the field is not read again.
        unsafe { release_text(core::ptr::read(&self.text), self.engine.as_deref()) }
    }
}

/// A hold of a key's declaration that lies in a place of its session's own (what a cached sample
/// keeps, as zenoh-pico's copies its publisher's declaration), reaching its engine without counting
/// it, as a [`PlacedKey`] does, and given back to it as it goes.
#[cfg(feature = "advanced")]
pub(crate) struct PlacedHold {
    held: KeyHold,
    engine: Option<crate::session::EngineUnder>,
}

#[cfg(feature = "advanced")]
impl PlacedHold {
    /// One more hold of `key`'s declaration, placed: refused, holding nothing, as a key made of
    /// `key` is (`DeclaredKeyexpr::take`).
    ///
    /// # Safety
    /// As [`PlacedKey::of`].
    pub(crate) unsafe fn of(key: &DeclaredKeyexpr) -> Result<Self, ZResult> {
        let held = key.take()?;
        // SAFETY: the caller's.
        let engine = key
            .engine
            .as_ref()
            .map(|hold| unsafe { crate::session::under(hold) });
        Ok(Self { held, engine })
    }
}

#[cfg(feature = "advanced")]
impl Drop for PlacedHold {
    fn drop(&mut self) {
        give_back(
            core::mem::replace(&mut self.held, KeyHold::NONE),
            self.engine.as_deref(),
        );
    }
}

/// The key a program's owned struct `key` is, read where it lies: the first five words of the struct
/// are the key whatever it holds, which a loan names only for a key that holds an engine ([`declared_of`]).
#[cfg(test)]
pub(crate) fn owned_key(key: &z_owned_keyexpr_t) -> &DeclaredKeyexpr {
    // SAFETY: an owned struct is laid out as a key (the assertion beside `DeclaredKeyexpr`), and
    // every test that reads one holds a live key in it.
    unsafe { &*core::ptr::from_ref(key).cast::<DeclaredKeyexpr>() }
}

/// Whether an entity retracts itself naming its own key beside its id on a session whose role is
/// `mode`. pico names the entity's OWN key in every mode but client
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_wireexpr_t expr = _z_declared_keyexpr_alias_to_wire(&_Z_RC_IN_VAL(&s)->_key, zn);`): for a
/// subscriber that is not the key the subscription was announced on, which is the caller's.
pub(crate) fn retraction_names_key(mode: WhatAmI) -> bool {
    mode != WhatAmI::Client
}

/// What a door that makes a key of a caller's text, or canonizes the text, does with it: the flags [`key_from`] reads, the whole difference between those doors.
mod how {
    /// `out` is a view (`z_view_keyexpr_t`) of the text where it lies.
    pub(super) const VIEW: u8 = 1;
    /// `out` is an owned key (`z_owned_keyexpr_t`) holding the text's form.
    pub(super) const OWNED: u8 = 1 << 1;
    /// A text not in canon form is refused, and so is one past the bound for an owned key. Never
    /// with `CANONIZE`, whose form needs no check.
    pub(super) const CHECK: u8 = 1 << 2;
    /// The text's canonical form is taken: written over the caller's bytes where no owned key is
    /// made, into the owned key where one is.
    pub(super) const CANONIZE: u8 = 1 << 3;
    /// The text ends at its NUL, which a text canonized where it lies is terminated with again.
    pub(super) const NUL: u8 = 1 << 4;
    /// The text's length is read at `len_at`, and the form's length written back there.
    pub(super) const LEN_AT: u8 = 1 << 5;
}

/// Whether a key of `form`, in canon form, is deeper than the build's matcher relates
/// (`MAX_KEYEXPR_CHUNKS`): such a key meets no other there, so a declaration and a put of it would
/// answer success and reach nobody. Refused where the key is made, as one the build has no room
/// for; a build whose tables grow relates a key of any depth and counts nothing.
fn too_deep(form: &[u8]) -> bool {
    use wz_session_core::keyexpr_match::{MAX_KEYEXPR_CHUNKS, REFUSES_DEEP_KEYS};
    REFUSES_DEEP_KEYS && form.split(|&byte| byte == b'/').count() > MAX_KEYEXPR_CHUNKS
}

/// The one body of every door that makes a key of a caller's text (the view and owned
/// constructors, checked, unchecked and canonizing) or canonizes the text where it lies,
/// as `flags` ([`how`]) says. Each such door is a call of it, so each step of the walk is reached
/// from one place: the canon judgement ([`canon_status`]), the in-place canonizer and the
/// canonizing store ([`key_make`]), where each door carried the copy it reached inlined.
///
/// The doors' answers: `Z_ERR_NULL` for no object, no length or no text; `Z_EINVAL` for a length
/// no object has, at which nothing is read; `Z_EINVAL` for a text that is not UTF-8; `Z_EINVAL` for an object of a text not in canon form; `_Z_ERR_SYSTEM_OUT_OF_MEMORY` for an owned key past the bound
/// (`MAX_KEYEXPR_BYTES`) and for a key deeper than the build relates ([`too_deep`]); the
/// canonizer's status for a text no canonizing makes a key of.
/// An owned key is null and a view empty before anything is read, so a refusal leaves them so, where
/// zenoh-pico leaves a checked view as it was (cell `z_view_keyexpr_from_str 0 scene-refused`).
///
/// # Safety
/// `out` is null or a valid, writable object of the kind `flags` names; `text` is null or
/// points at the bytes `flags` says (up to a NUL, `len` or `*len_at`), writable where the text is
/// canonized where it lies, and outliving a view of it; `len_at` is null or valid and writable.
#[inline(never)]
unsafe fn key_from(
    out: *mut c_void,
    text: *mut c_char,
    len: usize,
    len_at: *mut usize,
    flags: u8,
) -> ZResult {
    let has = |flag: u8| flags & flag != 0;
    if has(how::VIEW | how::OWNED) {
        if out.is_null() {
            return Z_ERR_NULL;
        }
        // A null key and an empty view are the same words (the assertion below).
        *out.cast::<z_owned_keyexpr_t>() = z_owned_keyexpr_t::null_value();
    }
    if text.is_null() || (has(how::LEN_AT) && len_at.is_null()) {
        return Z_ERR_NULL;
    }
    let len = if has(how::NUL) {
        c_str_len(text)
    } else if has(how::LEN_AT) {
        *len_at
    } else {
        len
    };
    if len > isize::MAX as usize {
        return Z_EINVAL;
    }
    let bytes = core::slice::from_raw_parts(text.cast::<u8>(), len);
    // The form of a text that stays where it lies is judged as the text is read, and one of ASCII
    // bytes is UTF-8 with no second reading; an owned key's form is judged where the key is stored.
    // A view is not held to the bound of a stored key.
    let form = if has(how::CHECK | how::CANONIZE) && !has(how::OWNED) {
        canon_status(bytes).ok()
    } else {
        None
    };
    if form.is_none() && has(how::CHECK) && !has(how::OWNED) {
        return Z_EINVAL;
    }
    if form != Some(CanonBytes::Ascii) && crate::abi::text_of(bytes).is_none() {
        return Z_EINVAL;
    }
    if has(how::OWNED) {
        // The text is the one part of a key with nothing on its left, so it is judged or
        // canonized, held to the bound and stored by the body the concatenation and the join use.
        // pico copies the text and canonizes the copy (`vendor/zenoh-pico/src/api/api.c` @
        // `z_keyexpr_canonize((char *)_z_string_data(&key->_val._inner._keyexpr),`), answering
        // its canonize status; a text taken as it is is kept as a concatenation keeps its result.
        // The form's length is written back where the door asks for it (`len_at` is null where
        // it does not).
        let parts = if has(how::CANONIZE) {
            KeyParts::Whole
        } else {
            KeyParts::Taken
        };
        return key_make(
            out.cast(),
            core::ptr::null(),
            text.cast(),
            len,
            parts,
            len_at,
        );
    }
    let len = if has(how::CANONIZE) && form.is_none() {
        // A text in canon form already is written nowhere: it may lie in memory no one writes to,
        // as a string literal does. Any other is canonized over the caller's own bytes, as pico
        // canonizes them, of any length: the form never grows, so it takes no buffer and no bound.
        // What is written is in canon form, and is text, each cut being at an ASCII byte, so it is
        // not read again.
        let bytes = core::slice::from_raw_parts_mut(text.cast::<u8>(), len);
        let written =
            match wz_session_core::keyexpr_canon::canonize_in_place(bytes, KeyexprDialect::Pico) {
                Ok(written) => written,
                Err(err) => return pico_canon_status(&err),
            };
        if has(how::LEN_AT) {
            *len_at = written;
        }
        if has(how::NUL) {
            *text.add(written) = 0;
        }
        written
    } else {
        len
    };
    if has(how::VIEW) {
        // A view made unchecked is its caller's to answer for, its depth with its form.
        if has(how::CHECK | how::CANONIZE)
            && too_deep(core::slice::from_raw_parts(text.cast::<u8>(), len))
        {
            return crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
        }
        *out.cast::<z_view_keyexpr_t>() = z_view_keyexpr_t {
            _start: text.cast(),
            _len: len,
            _pad: [0; 4],
        };
    }
    Z_OK
}

/// [`key_from`] as the whole answer of a door.
///
/// # Safety
/// As [`key_from`]'s.
unsafe fn key_door(
    out: *mut c_void,
    text: *mut c_char,
    len: usize,
    len_at: *mut usize,
    flags: u8,
) -> ZResult {
    guarded(|| key_from(out, text, len, len_at, flags))
}

// An owned key's struct and a view's are each six words, and the null value of either is all zero.
const _: () = assert!(
    core::mem::size_of::<z_view_keyexpr_t>() == core::mem::size_of::<z_owned_keyexpr_t>()
        && core::mem::align_of::<z_view_keyexpr_t>() == core::mem::align_of::<z_owned_keyexpr_t>()
);

/// Build a view keyexpr borrowing the caller's C string (pico
/// `z_view_keyexpr_from_str`). The keyexpr must be valid UTF-8 and in canon
/// form; the caller keeps `name` alive for the view's lifetime.
///
/// A text that is not canon is refused with `Z_EINVAL`, as pico's documented
/// contract says ("This function will fail if the string is not in canon
/// form", `vendor/zenoh-pico/include/zenoh-pico/api/primitives.h` @
/// `z_result_t z_view_keyexpr_from_str(`) and its body does
/// (`vendor/zenoh-pico/src/api/api.c` @
/// `if (_z_keyexpr_is_canon(name, len) != Z_KEYEXPR_CANON_SUCCESS) {`). Before
/// it, `a//b` and `a/b/` were viewed, declared and published under where pico
/// refuses them at this call.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_from_str(
    keyexpr: *mut z_view_keyexpr_t,
    name: *const c_char,
) -> ZResult {
    key_door(
        keyexpr.cast(),
        name.cast_mut(),
        0,
        core::ptr::null_mut(),
        how::VIEW | how::CHECK | how::NUL,
    )
}

/// Build a view keyexpr WITHOUT validating it (pico
/// `z_view_keyexpr_from_str_unchecked`).
///
/// Returns `void`, not a result — that is pico's signature, and it is the whole
/// point of the "unchecked" variant: the caller asserts the string is already a
/// canon keyexpr, so there is no failure to report. wz's checked
/// [`z_view_keyexpr_from_str`] validates UTF-8 and rejects; this one records the
/// borrow as given.
///
/// wz still refuses to build a view over a NULL pointer or non-UTF-8 bytes, and
/// leaves the view EMPTY in that case rather than storing a pointer it cannot
/// later read as `&str`. That is narrower than pico, which would store the
/// bytes and misbehave later, and it is deliberate: with no error channel, an
/// empty keyexpr surfaces at the next publish instead of as undefined
/// behaviour inside the library.
///
/// Canon form is the caller's to hold, as upstream zenoh's `keyexpr::from_str_unchecked` leaves it
/// to its caller (`commons/zenoh-keyexpr/src/key_expr/borrowed.rs` @
/// `pub const unsafe fn from_str_unchecked(s: &str) -> &Self {`): a declaration, a put and a get of
/// the view carry its text as it is given, neither judged nor rewritten, and a text not in canon
/// form may be matched by nobody, or dropped by a router. A program that cannot answer for its text
/// asks the checked constructor, or the `_autocanonize` one, which rewrites it.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_from_str_unchecked(
    keyexpr: *mut z_view_keyexpr_t,
    name: *const c_char,
) {
    let _ = key_from(
        keyexpr.cast(),
        name.cast_mut(),
        0,
        core::ptr::null_mut(),
        how::VIEW | how::NUL,
    );
}

/// Build a view keyexpr borrowing `len` bytes of the caller's buffer (pico
/// `z_view_keyexpr_from_substr`).
///
/// The substring form exists because a keyexpr is frequently a SLICE of a
/// larger buffer a program already holds — `z_querier.c` builds
/// `demo/example/**` and then re-views a prefix of it — and copying to
/// NUL-terminate would defeat the whole point of a borrowing view.
///
/// UTF-8 and canon form are validated over exactly those `len` bytes, matching
/// the checked [`z_view_keyexpr_from_str`] (which pico implements as this
/// function): a view this crate stores must be readable as `&str` at every
/// later publish, and a text that is not canon is refused with `Z_EINVAL`.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_from_substr(
    keyexpr: *mut z_view_keyexpr_t,
    name: *const c_char,
    len: usize,
) -> ZResult {
    key_door(
        keyexpr.cast(),
        name.cast_mut(),
        len,
        core::ptr::null_mut(),
        how::VIEW | how::CHECK,
    )
}

/// Build a view keyexpr over `len` bytes WITHOUT validating it (pico
/// `z_view_keyexpr_from_substr_unchecked`). Same no-error-channel contract as
/// [`z_view_keyexpr_from_str_unchecked`], including leaving the view EMPTY
/// rather than storing bytes this crate could not later read as `&str`, and
/// the text's canon form being the caller's to hold: it is sent as given.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_from_substr_unchecked(
    keyexpr: *mut z_view_keyexpr_t,
    name: *const c_char,
    len: usize,
) {
    let _ = key_from(
        keyexpr.cast(),
        name.cast_mut(),
        len,
        core::ptr::null_mut(),
        how::VIEW,
    );
}

/// `true` iff the view keyexpr is empty (pico `z_view_keyexpr_is_empty`).
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_is_empty(keyexpr: *const z_view_keyexpr_t) -> bool {
    guard_val(|| keyexpr.is_null() || (*keyexpr)._len == 0)
}

/// Borrow a view keyexpr immutably (pico `z_view_keyexpr_loan`).
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_loan(
    keyexpr: *const z_view_keyexpr_t,
) -> *const z_loaned_keyexpr_t {
    keyexpr as *const z_loaned_keyexpr_t
}

/// Borrow a view keyexpr mutably (pico `z_view_keyexpr_loan_mut`).
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_loan_mut(
    keyexpr: *mut z_view_keyexpr_t,
) -> *mut z_loaned_keyexpr_t {
    keyexpr as *mut z_loaned_keyexpr_t
}

/// Reset a view keyexpr to empty (pico `z_view_keyexpr_empty`).
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_empty(keyexpr: *mut z_view_keyexpr_t) {
    if !keyexpr.is_null() {
        *keyexpr = z_view_keyexpr_t {
            _start: core::ptr::null(),
            _len: 0,
            _pad: [0usize; 4],
        };
    }
}

/// Expose a loaned keyexpr as a borrowed view string (pico
/// `z_keyexpr_as_view_string`). The string view aliases the keyexpr's bytes.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_as_view_string(
    keyexpr: *const z_loaned_keyexpr_t,
    string: *mut z_view_string_t,
) -> ZResult {
    guarded(|| {
        if string.is_null() {
            return Z_ERR_NULL;
        }
        let (start, len, rc) = match keyexpr.as_ref() {
            Some(key) => (key._start, key._len, Z_OK),
            None => (core::ptr::null(), 0, Z_ERR_NULL),
        };
        *string = z_view_string_t {
            _start: start,
            _len: len,
            _pad: [0usize; 2],
        };
        rc
    })
}

/// Borrow a view string (pico `z_view_string_loan`). The loaned form is a
/// `{ start, len }` borrow, read by `z_string_data` / `z_string_len`.
#[no_mangle]
pub unsafe extern "C" fn z_view_string_loan(
    string: *const z_view_string_t,
) -> *const z_loaned_string_t {
    string as *const z_loaned_string_t
}

// --- declared keyexpr (the `z_declare_keyexpr` family) ---------------------

/// Declare a keyexpr, binding it to a numerical id on every connected peer
/// (pico `z_declare_keyexpr`, which is `_z_declared_keyexpr_declare` on the
/// caller's key).
///
/// The id is announced on every live face and REPLAYED onto faces that connect
/// later (`SharedSession::declare_keyexpr` / `face_up`), so a program that
/// declares before its first peer — which upstream's `z_put.c` does whenever it
/// wins the race — still publishes aliased to that peer. A key that already
/// carries a whole-key declaration on this session shares it rather than
/// declaring again, as upstream's does.
///
/// Returns `_Z_ERR_SYSTEM_OUT_OF_MEMORY` when the session holds no more declarations:
/// its table of them is at the `MAX_DECLARED_KEYEXPRS` it opened under, or the wire's
/// alias space is exhausted. Refusing beats wrapping: a reused id would silently
/// re-point a peer's live alias at a different keyexpr.
///
/// The text the key holds is declared as it is, as zenoh-pico declares it: its form was judged where
/// the key was made, and is the caller's to answer for in an unchecked view.
#[no_mangle]
pub unsafe extern "C" fn z_declare_keyexpr(
    zs: *const z_loaned_session_t,
    declared: *mut z_owned_keyexpr_t,
    keyexpr: *const z_loaned_keyexpr_t,
) -> ZResult {
    // With the doors that state a set, this door is theirs stating none: one body for both.
    #[cfg(feature = "keyexpr-on-links")]
    {
        // SAFETY: the caller's; null options state no set.
        unsafe { crate::link_sets::keyexpr_on(zs, declared, keyexpr, core::ptr::null()) }
    }
    #[cfg(not(feature = "keyexpr-on-links"))]
    {
        // SAFETY: the caller's.
        guarded(|| unsafe { declare_keyexpr_on(zs, declared, keyexpr, DoorLinks::NONE) })
    }
}

/// [`z_declare_keyexpr`]'s body, the declaration told to the links of `links`, which a
/// zext door's `links` admitted (`DoorLinks::NONE` for every link): its refusal answered after a
/// null `declared` and before anything else, and nothing declared, and `declared` left null, on any
/// refusal.
///
/// # Safety
/// As [`z_declare_keyexpr`].
pub(crate) unsafe fn declare_keyexpr_on(
    zs: *const z_loaned_session_t,
    declared: *mut z_owned_keyexpr_t,
    keyexpr: *const z_loaned_keyexpr_t,
    links: DoorLinks,
) -> ZResult {
    if declared.is_null() {
        return Z_ERR_NULL;
    }
    let key = || {
        let links = links.admitted()?;
        let (state, literal) = crate::session::declaration_prologue(
            zs,
            keyexpr,
            crate::session::OnClosed::Declare,
            Some(crate::session::Told::Key),
            // A key is no entity, so no set is read off a row.
            #[cfg(feature = "entity-link-table")]
            (
                None,
                &mut wz_session_core::link_restriction::LinkRestriction::Any,
            ),
        )?;
        DeclaredKeyexpr::declare_on(engine_held(state), literal, declared_of(keyexpr), links)
    };
    match key() {
        Ok(key) => {
            owned_keyexpr_at(declared, key);
            Z_OK
        }
        Err(code) => {
            *declared = z_owned_keyexpr_t::null_value();
            code
        }
    }
}

/// Retract a keyexpr declaration (pico `z_undeclare_keyexpr`). Consumes the
/// moved value on every path, including the error paths — pico's `z_move`
/// contract.
///
/// Upstream's three answers, in its order (`vendor/zenoh-pico/src/api/api.c` @
/// `z_result_t z_undeclare_keyexpr(const z_loaned_session_t *zs, z_moved_keyexpr_t *keyexpr) {`):
/// `Z_EINVAL` for a key that carries no declaration, before the session is
/// looked at; `Z_ERR_KEYEXPR_DECLARED_ON_ANOTHER_SESSION` for one the session
/// did not make, a loan of no session (a dropped one) included; and otherwise
/// the retraction — which happens only when this key is the LAST holder
/// (`strong_count == 1`), because an entity declared on the same key shares
/// the declaration and still needs it. Here that last-holder rule is the
/// refcount's own: dropping the key retracts exactly when nothing else holds
/// the declaration. A retraction the session's close came before, on another
/// thread, answers `Z_ERR_SESSION_CLOSED`; one made after the close answers
/// `Z_OK`, as zenoh-pico's. A null session pointer, which zenoh-pico reads through,
/// answers `Z_ERR_NULL`.
#[no_mangle]
pub unsafe extern "C" fn z_undeclare_keyexpr(
    zs: *const z_loaned_session_t,
    keyexpr: *mut z_moved_keyexpr_t,
) -> ZResult {
    guarded(|| {
        if keyexpr.is_null() {
            return Z_ERR_NULL;
        }
        // Take the value out first so the owned key is released and the
        // caller's struct nulled whether or not the session resolves.
        let live = !(*keyexpr)._this._start.is_null();
        let key = live.then(|| core::ptr::read(keyexpr.cast::<DeclaredKeyexpr>()));
        (*keyexpr)._this = z_owned_keyexpr_t::null_value();
        let Some(key) = key else {
            return Z_EINVAL;
        };
        if key.row_address().is_none() {
            return Z_EINVAL;
        }
        if zs.is_null() {
            return Z_ERR_NULL;
        }
        match session_handle(zs) {
            Some(state) if key.declared_on(engine_ref(state)) => key.undeclare(),
            _ => Z_ERR_KEYEXPR_DECLARED_ON_ANOTHER_SESSION,
        }
        // A key refused above drops here, retracting the declaration if it was the last holder.
    })
}

/// Let go of the key whose block is `block`, its family's release: the declaration it holds goes
/// back first, retracting it when this key was its last holder, then its text.
///
/// R2959 — a drop RETRACTS the declaration when the dropped key was its last holder, as zenoh-pico's
/// does: its key holds the declaration through a refcount whose clear undeclares
/// (`vendor/zenoh-pico/src/session/keyexpr.c` @ `void _z_keyexpr_wire_declaration_clear(`), and a
/// publisher dropped by a real pico program retracts its key's declaration on the wire, measured by
/// `pico_keyexpr_declaration_twice_and_diff.rs`. The session the retraction needs is the one the
/// key holds, not an argument.
///
/// # Safety
/// `block` is a live owned key's block (its first word, the text, not null), let go of once.
unsafe fn release_key(block: *mut u8) -> ZResult {
    // SAFETY: the caller's: the block is a live key's words, dropped once, here.
    unsafe { core::ptr::drop_in_place(block.cast::<DeclaredKeyexpr>()) };
    Z_OK
}

// A key's first word is its text, never null while the key stands: the family's check reads it,
// and its drop lets the whole block go.
crate::abi::impl_handle_ownership7!(
    z_owned_keyexpr_t,
    z_loaned_keyexpr_t,
    z_moved_keyexpr_t,
    block release_key,
    z_internal_keyexpr_null,
    z_internal_keyexpr_check,
    z_keyexpr_loan,
    z_keyexpr_loan_mut,
    z_keyexpr_move,
    z_keyexpr_take,
    z_keyexpr_drop
);

// --- R311y559: the keyexpr ALGEBRA + the owned constructors -----------------
//
// Every export below is a symbol the real `libzenohpico.so` defines and this
// cdylib did not (`wz-integration-tests/tests/pico_abi_symbol_census.rs`).
//
// None of them re-derives keyexpr semantics. Canonization routes through
// `wz_session_core::keyexpr_canon`'s one walk and the set relations
// through `wz_session_core::keyexpr_match`, which are the SSOTs the wire path
// already uses — a second reading of the grammar
// here would be a copy that drifts from the one the wire obeys, and the
// drift would be invisible to every test that reads only this copy.

/// pico `z_keyexpr_intersection_level_t` (`api/constants.h:112-117`).
pub type z_keyexpr_intersection_level_t = core::ffi::c_int;
/// The two key expressions do not intersect.
pub const Z_KEYEXPR_INTERSECTION_LEVEL_DISJOINT: z_keyexpr_intersection_level_t = 0;
/// They intersect: some key expression is included by both.
pub const Z_KEYEXPR_INTERSECTION_LEVEL_INTERSECTS: z_keyexpr_intersection_level_t = 1;
/// The left one is a superset of the right one.
pub const Z_KEYEXPR_INTERSECTION_LEVEL_INCLUDES: z_keyexpr_intersection_level_t = 2;
/// They are equal.
pub const Z_KEYEXPR_INTERSECTION_LEVEL_EQUALS: z_keyexpr_intersection_level_t = 3;

/// The bytes of a key past its row: padding, which a typed write of the key leaves uninitialized.
const PAST_ROW: core::ops::Range<usize> = core::mem::offset_of!(DeclaredKeyexpr, row)
    + core::mem::size_of::<Option<wz_session_core::session_tables::KeyexprHandle>>()
    ..core::mem::size_of::<DeclaredKeyexpr>();

/// The sixth word of a program's struct that holds a key of its own. A view's is zero, as every word
/// past its length is, so a door handed the loan of either, which are one type to C, tells a key it
/// may move from a text the caller keeps ([`z_keyexpr_take_from_loaned`]): no other word does, a key
/// of no session naming no engine as a view names none.
const OWN_KEY: usize = 1;

/// Write `key` where the program holds it, `dst`, replacing whatever `dst` held: its first five
/// words are the key ([`DeclaredKeyexpr`]), which the program owns from here on, and its sixth says
/// so ([`OWN_KEY`]), so a program that copies or compares the struct whole reads no word left
/// unwritten.
/// A key's wire form is asked of the key ([`wire_key_of`]), which is the only place that can tell
/// a whole-key declaration from a prefix one.
///
/// # Safety
/// `dst` is valid and writable, and holds no live key (null, or one let go of).
unsafe fn owned_keyexpr_at(dst: *mut z_owned_keyexpr_t, key: DeclaredKeyexpr) {
    let at = dst.cast::<DeclaredKeyexpr>();
    // SAFETY: the caller's: the struct is laid out as a key and its one word past it (the
    // assertions beside `DeclaredKeyexpr`), and holds nothing to let go of.
    unsafe {
        at.write(key);
        // The key's bytes past its row lie in the first word of `_pad`, which the program copies
        // and reads as the word it declares, so they are written too, zero.
        dst.cast::<u8>()
            .add(PAST_ROW.start)
            .write_bytes(0, PAST_ROW.len());
        core::ptr::addr_of_mut!((*dst)._pad[1]).write(OWN_KEY);
    }
}

/// Build an owned keyexpr from a NUL-terminated string (pico
/// `z_keyexpr_from_str`), the text taken as it is, never canonized.
///
/// A text not in canon form is refused with `Z_EINVAL`, as zenoh and zenoh-c refuse it, where
/// zenoh-pico copies it unjudged (`vendor/zenoh-pico/src/api/api.c` @
/// `return _z_declared_keyexpr_from_substr(&key->_val, name, len);`): a key's form is judged where
/// the key is made and nowhere after, so no door sends a text a constructor here did not admit. A
/// program whose text needs rewriting asks the `_autocanonize` sibling.
///
/// # Safety
/// `keyexpr` must be valid and writable; `name` must be null or a valid
/// NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_from_str(
    keyexpr: *mut z_owned_keyexpr_t,
    name: *const c_char,
) -> ZResult {
    key_door(
        keyexpr.cast(),
        name.cast_mut(),
        0,
        core::ptr::null_mut(),
        how::OWNED | how::CHECK | how::NUL,
    )
}

/// Build an owned keyexpr from an explicitly-sized substring (pico
/// `z_keyexpr_from_substr`), the text taken as [`z_keyexpr_from_str`] takes it.
///
/// # Safety
/// `keyexpr` must be valid and writable; `name` must be null or point at `len`
/// readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_from_substr(
    keyexpr: *mut z_owned_keyexpr_t,
    name: *const c_char,
    len: usize,
) -> ZResult {
    key_door(
        keyexpr.cast(),
        name.cast_mut(),
        len,
        core::ptr::null_mut(),
        how::OWNED | how::CHECK,
    )
}

/// Build an owned keyexpr from a NUL-terminated string, CANONIZING it first
/// (pico `z_keyexpr_from_str_autocanonize`): the substring form over the string's
/// length, as pico's is.
///
/// # Safety
/// As [`z_keyexpr_from_str`].
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_from_str_autocanonize(
    keyexpr: *mut z_owned_keyexpr_t,
    name: *const c_char,
) -> ZResult {
    key_door(
        keyexpr.cast(),
        name.cast_mut(),
        0,
        core::ptr::null_mut(),
        how::OWNED | how::CANONIZE | how::NUL,
    )
}

/// Build an owned keyexpr from a substring, canonizing it and writing the
/// canonical LENGTH back through `len` (pico
/// `z_keyexpr_from_substr_autocanonize`).
///
/// `len` is in/out, which is upstream's signature and not an accident:
/// canonization only ever SHRINKS a keyexpr (`$*` collapses, `*` after `**` is
/// absorbed), so the caller needs the new length to keep its own view in step.
///
/// # Safety
/// `keyexpr` must be valid and writable; `name` must be null or point at
/// `*len` readable bytes; `len` must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_from_substr_autocanonize(
    keyexpr: *mut z_owned_keyexpr_t,
    name: *const c_char,
    len: *mut usize,
) -> ZResult {
    key_door(
        keyexpr.cast(),
        name.cast_mut(),
        0,
        len,
        how::OWNED | how::CANONIZE | how::LEN_AT,
    )
}

/// Copy a keyexpr into an owned one (pico `z_keyexpr_clone`, which is
/// `_z_declared_keyexpr_copy`).
///
/// R2959 — the clone SHARES the source's declaration. This used to make every
/// clone a literal, on the argument that a clone carrying the id would publish
/// on a declaration it held no reference to. The declaration is held now
/// (its hold of the declaration), so the clone holds exactly such a reference, and a
/// literal clone is no longer the safe direction but a divergence: upstream's
/// copy clones the refcount (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `dst->_declaration = _z_keyexpr_wire_declaration_rc_clone(&src->_declaration);`).
///
/// # Safety
/// `dst` must be valid and writable; `src` must be null or a live loaned
/// keyexpr.
// Out of line: `z_keyexpr_take_from_loaned` of a view is a clone that empties its source, and
// carried a copy of this body.
#[inline(never)]
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_clone(
    dst: *mut z_owned_keyexpr_t,
    src: *const z_loaned_keyexpr_t,
) -> ZResult {
    guarded(|| {
        if dst.is_null() {
            return Z_ERR_NULL;
        }
        *dst = z_owned_keyexpr_t::null_value();
        // The copy of a key of no text is one, as pico's is.
        let Some(text) = keyexpr_str(src) else {
            return crate::abi::vacant_code(src, Z_OK);
        };
        // A copy is the key extended by nothing. One its declaration's count or the heap has no
        // room for is refused, and `dst` stays null.
        match DeclaredKeyexpr::made_of(declared_of(src), text) {
            Ok(key) => {
                owned_keyexpr_at(dst, key);
                Z_OK
            }
            Err(code) => code,
        }
    })
}

/// Adopt a loaned keyexpr into an owned one (pico
/// `z_keyexpr_take_from_loaned`).
///
/// The loan of an owned key is that key, so it is MOVED, its text, its declaration and its hold of
/// the session with it, and the source is left null, as zenoh-pico moves it. The loan of a view
/// (`OWN_KEY` tells the two apart) reads text its caller keeps, so the key taken is a copy and the
/// view is left empty.
///
/// # Safety
/// `dst` must be valid and writable; `src` must be null or a live mutable loan of an owned keyexpr
/// or of a view, the only two a program is handed.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_take_from_loaned(
    dst: *mut z_owned_keyexpr_t,
    src: *mut z_loaned_keyexpr_t,
) -> ZResult {
    guarded(|| {
        // SAFETY: the caller's: a mutable loan is of a struct of six words, a key's or a view's.
        if src
            .cast::<z_owned_keyexpr_t>()
            .as_ref()
            .is_some_and(|key| key._pad[1] == OWN_KEY)
        {
            return crate::ffi::step(|| {
                crate::abi::take_loaned(
                    dst.cast(),
                    src.cast(),
                    core::mem::size_of::<z_owned_keyexpr_t>(),
                )
            });
        }
        // A null loan is refused as the copy of none is, `dst` left null.
        let rc = crate::ffi::step(|| z_keyexpr_clone(dst, src as *const z_loaned_keyexpr_t));
        if rc == Z_OK {
            (*src)._start = core::ptr::null();
            (*src)._len = 0;
        }
        rc
    })
}

/// Append `right[..len]` to `left` (pico `z_keyexpr_concat`).
///
/// Concatenation is TEXTUAL, with no separator inserted — upstream appends the
/// bytes as given, so `concat("a/b", "c")` is `a/bc` and a caller wanting a new
/// chunk passes `"/c"`. Nothing is rewritten: a `*` meeting a `*` at the seam is
/// refused with `Z_EINVAL`, as both originals refuse it
/// (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `if (left_data[left_len - 1] == '*' && len > 0 && right[0] == '*') {`). A result not in
/// canon form (`"a/**" + "/*"`) is refused with `Z_EINVAL`, as upstream zenoh
/// refuses it (`zenoh/src/api/key_expr.rs` @
/// `key_expr: OwnedKeyExpr::try_from(format!("{self}{s}"))?,`), where zenoh-pico keeps it.
///
/// # Safety
/// `key` must be valid and writable; `left` must be null or a live loaned
/// keyexpr; `right` must be null or point at `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_concat(
    key: *mut z_owned_keyexpr_t,
    left: *const z_loaned_keyexpr_t,
    right: *const c_char,
    len: usize,
) -> ZResult {
    guarded(|| {
        key_make(
            key,
            left,
            right.cast(),
            len,
            KeyParts::Appended,
            core::ptr::null_mut(),
        )
    })
}

/// What an owned key is made of ([`key_make`]), as data, so every door hands its parts in the
/// registers of one call.
#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyParts {
    /// A whole text, canonized: the owned canonizing constructors.
    Whole,
    /// A whole text taken only as it is: the owned checked constructors.
    Taken,
    /// The left key and `len` bytes appended as given: `z_keyexpr_concat`.
    Appended,
    /// The left key, a `/` and a loaned key, canonized: `z_keyexpr_join`.
    Joined,
}

/// The one body that makes an owned key of text, every door that makes one of more than a copy
/// reaching it (the canonizing constructors, `z_keyexpr_concat`, `z_keyexpr_join`): the parts are
/// read, judged and canonized as `parts` says by the session core's walk
/// ([`canonize_parts_as`]) into a buffer of the bound, and the form is kept with `left`'s
/// declaration while it still begins with the bytes that declaration covers
/// ([`DeclaredKeyexpr::made_of`]). Appended bytes are taken only as they are: a `*` meeting a
/// `*` at the seam is refused with `Z_EINVAL`, and so is a result not in canon form
/// ([`PartsForm::AsGiven`]). A whole text is the appended bytes of an empty left, so it
/// meets no seam, and is canonized or taken as it is as the door says.
///
/// The bound is held to the form and not to the text, as pico keeps only the form: a form past the
/// bound is refused as a key past pico's heap is (`_Z_ERR_SYSTEM_OUT_OF_MEMORY`,
/// `vendor/zenoh-pico/src/session/keyexpr.c` @
/// `return _z_string_check(&dst->_keyexpr) ? _Z_RES_OK : _Z_ERR_SYSTEM_OUT_OF_MEMORY;`). A text
/// no canonizing makes a key of is answered with pico's canonize status for the cause where the
/// parts are canonized, as its join and its canonizing constructor answer
/// (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(_z_keyexpr_canonize((char *)key->_keyexpr._slice.start, &key->_keyexpr._slice.len),`),
/// and every refusal of parts taken as given with pico's `_Z_ERR_INVALID` (`Z_EINVAL`), the one
/// refusal its concatenation has (`vendor/zenoh-pico/src/session/keyexpr.c` @
/// `_Z_ERROR_RETURN(_Z_ERR_INVALID);`). `Z_ERR_NULL` for no object, and for no key on either side;
/// a key of no text is read as the empty text it is, as pico reads it; `Z_EINVAL` for bytes that are
/// not UTF-8, and for no bytes where `len` states some. `out` is null before anything is
/// read, so a refusal leaves it so. The form's length is written at `len_at` on success where it
/// is not null.
///
/// # Safety
/// `out` is null or valid and writable; `left` is null or a live loaned keyexpr, and is not read
/// for a whole text; for a joined key `right` is null or a live loaned keyexpr, and otherwise null
/// or pointing at `len` readable bytes; `len_at` is null or valid and writable.
#[inline(never)]
unsafe fn key_make(
    out: *mut z_owned_keyexpr_t,
    left: *const z_loaned_keyexpr_t,
    right: *const u8,
    len: usize,
    parts: KeyParts,
    len_at: *mut usize,
) -> ZResult {
    if out.is_null() {
        return Z_ERR_NULL;
    }
    *out = z_owned_keyexpr_t::null_value();
    let joined = parts == KeyParts::Joined;
    if (left.is_null() && (joined || parts == KeyParts::Appended)) || (joined && right.is_null()) {
        return Z_ERR_NULL;
    }
    // Null for a whole text, whose left is no key.
    let head = keyexpr_str(left).unwrap_or("");
    let (seam, tail, form): (&[u8], &str, PartsForm) = if joined {
        let tail = keyexpr_str(right.cast()).unwrap_or("");
        (b"/".as_slice(), tail, PartsForm::Canonized)
    } else {
        let tail = if len == 0 {
            ""
        } else if right.is_null() {
            return Z_EINVAL;
        } else {
            match crate::abi::text_of(core::slice::from_raw_parts(right, len)) {
                Some(tail) if head.ends_with('*') && tail.starts_with('*') => return Z_EINVAL,
                Some(tail) => tail,
                None => return Z_EINVAL,
            }
        };
        let form = if parts == KeyParts::Whole {
            PartsForm::Canonized
        } else {
            PartsForm::AsGiven
        };
        (b"".as_slice(), tail, form)
    };
    let mut room =
        core::mem::MaybeUninit::<[u8; wz_session_core::caps::MAX_KEYEXPR_BYTES]>::uninit();
    let canon = match canonize_parts_as(
        &[head.as_bytes(), seam, tail.as_bytes()],
        wz_session_core::bounded::zeroed_room(&mut room),
        KeyexprDialect::Pico,
        form,
    ) {
        Ok(canon) => canon,
        Err(PartsRefusal::Canon(KeyexprCanonError::ExceedsCapacity)) => {
            return crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY
        }
        Err(PartsRefusal::Canon(err)) if form == PartsForm::Canonized => {
            return pico_canon_status(&err)
        }
        Err(_) => return Z_EINVAL,
    };
    if too_deep(canon.as_bytes()) {
        return crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
    }
    match DeclaredKeyexpr::made_of(declared_of(left), canon) {
        Ok(key) => owned_keyexpr_at(out, key),
        Err(code) => return code,
    }
    if !len_at.is_null() {
        *len_at = canon.len();
    }
    Z_OK
}

/// Join two keyexprs with a `/` and canonize (pico `z_keyexpr_join`).
///
/// # Safety
/// `key` must be valid and writable; `left` / `right` must be null or live
/// loaned keyexprs.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_join(
    key: *mut z_owned_keyexpr_t,
    left: *const z_loaned_keyexpr_t,
    right: *const z_loaned_keyexpr_t,
) -> ZResult {
    guarded(|| {
        key_make(
            key,
            left,
            right.cast(),
            0,
            KeyParts::Joined,
            core::ptr::null_mut(),
        )
    })
}

/// Whether two keyexprs denote the same set (pico `z_keyexpr_equals`).
///
/// STRING equality on the canon forms, which is what upstream's
/// `_z_declared_keyexpr_equals` reduces to — a canon keyexpr is a normal form,
/// so two canon strings denote the same set iff they are the same string.
///
/// # Safety
/// `l` / `r` must be null or live loaned keyexprs.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_equals(
    l: *const z_loaned_keyexpr_t,
    r: *const z_loaned_keyexpr_t,
) -> bool {
    key_pair(l, r, ask::EQUALS) == Z_KEYEXPR_INTERSECTION_LEVEL_EQUALS
}

/// The relations [`key_pair`] is asked of two keys; it answers the strongest asked that holds.
mod ask {
    /// The two are the same text.
    pub(super) const EQUALS: u8 = 1;
    /// The left key's set contains the right one's.
    pub(super) const INCLUDES: u8 = 1 << 1;
    /// The two sets share a member.
    pub(super) const INTERSECTS: u8 = 1 << 2;
}

/// The strongest of the relations `asks` ([`ask`]) names that holds between two loaned
/// keyexprs, asked strongest first, and `Z_KEYEXPR_INTERSECTION_LEVEL_DISJOINT` when none holds
/// or either key is null or not UTF-8. The one body of every door that relates two keys, so the
/// two texts are read and each matcher is reached from one place, where each door carried the
/// matchers it asked inlined.
///
/// # Safety
/// `l` / `r` must be null or live loaned keyexprs.
#[inline(never)]
unsafe fn key_pair(
    l: *const z_loaned_keyexpr_t,
    r: *const z_loaned_keyexpr_t,
    asks: u8,
) -> z_keyexpr_intersection_level_t {
    let (Some(a), Some(b)) = (keyexpr_str(l), keyexpr_str(r)) else {
        return Z_KEYEXPR_INTERSECTION_LEVEL_DISJOINT;
    };
    if asks & ask::EQUALS != 0 && a == b {
        Z_KEYEXPR_INTERSECTION_LEVEL_EQUALS
    } else if asks & ask::INCLUDES != 0
        && wz_session_core::keyexpr_canon::keyexpr_includes_as_canon(a, b)
    {
        Z_KEYEXPR_INTERSECTION_LEVEL_INCLUDES
    } else if asks & ask::INTERSECTS != 0
        && wz_session_core::keyexpr_match::keyexpr_intersects(a, b)
    {
        Z_KEYEXPR_INTERSECTION_LEVEL_INTERSECTS
    } else {
        Z_KEYEXPR_INTERSECTION_LEVEL_DISJOINT
    }
}

/// Whether `l`'s set CONTAINS `r`'s (pico `z_keyexpr_includes`).
///
/// # Safety
/// As [`z_keyexpr_equals`].
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_includes(
    l: *const z_loaned_keyexpr_t,
    r: *const z_loaned_keyexpr_t,
) -> bool {
    key_pair(l, r, ask::INCLUDES) == Z_KEYEXPR_INTERSECTION_LEVEL_INCLUDES
}

/// Whether the two sets share a member (pico `z_keyexpr_intersects`).
///
/// # Safety
/// As [`z_keyexpr_equals`].
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_intersects(
    l: *const z_loaned_keyexpr_t,
    r: *const z_loaned_keyexpr_t,
) -> bool {
    key_pair(l, r, ask::INTERSECTS) == Z_KEYEXPR_INTERSECTION_LEVEL_INTERSECTS
}

/// The STRONGEST relation that holds between two keyexprs (pico
/// `z_keyexpr_relation_to`).
///
/// The order is upstream's own cascade (`api.c:186-195`) and it is ordered
/// strongest-first on purpose: equal keyexprs also include and intersect, so
/// testing `intersects` first would report the weakest true answer for every
/// input.
///
/// # Safety
/// As [`z_keyexpr_equals`].
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_relation_to(
    left: *const z_loaned_keyexpr_t,
    right: *const z_loaned_keyexpr_t,
) -> z_keyexpr_intersection_level_t {
    key_pair(left, right, ask::EQUALS | ask::INCLUDES | ask::INTERSECTS)
}

/// Whether `start[..len]` is already canonical (pico `z_keyexpr_is_canon`).
///
/// `Z_OK` for canon, and otherwise the status zenoh-pico's canon walk stops at, a rewrite or a
/// refusal, whichever comes first (`wz_session_core::keyexpr_canon::canon_status`), for bytes of
/// any length, UTF-8 or not, as zenoh-pico judges them
/// (`vendor/zenoh-pico/src/api/api.c` @
/// `z_result_t z_keyexpr_is_canon(const char *start, size_t len) { return _z_keyexpr_is_canon(start, len); }`).
/// pico returns a `z_result_t` rather than a bool here, and a caller writes
/// `if (z_keyexpr_is_canon(s, n) == 0)`. `Z_ERR_NULL` for no text.
///
/// # Safety
/// `start` must be null or point at `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_is_canon(start: *const c_char, len: usize) -> ZResult {
    guarded(|| {
        use crate::result::{
            Z_KEYEXPR_CANON_DOUBLE_STAR_AFTER_DOUBLE_STAR, Z_KEYEXPR_CANON_LONE_DOLLAR_STAR,
            Z_KEYEXPR_CANON_SINGLE_STAR_AFTER_DOUBLE_STAR,
        };
        use wz_session_core::keyexpr_canon::CanonStop;
        if start.is_null() {
            return Z_ERR_NULL;
        }
        let text = core::slice::from_raw_parts(start.cast::<u8>(), len);
        match wz_session_core::keyexpr_canon::canon_status(text) {
            Ok(_) => Z_OK,
            Err(CanonStop::LoneDollarStar) => Z_KEYEXPR_CANON_LONE_DOLLAR_STAR,
            Err(CanonStop::SingleStarAfterDoubleStar) => {
                Z_KEYEXPR_CANON_SINGLE_STAR_AFTER_DOUBLE_STAR
            }
            Err(CanonStop::DoubleStarAfterDoubleStar) => {
                Z_KEYEXPR_CANON_DOUBLE_STAR_AFTER_DOUBLE_STAR
            }
            Err(CanonStop::Refused(err)) => pico_canon_status(&err),
        }
    })
}

/// wz's typed canon error as pico's `zp_keyexpr_canon_status_t`
/// (`api/constants.h:90-100`).
///
/// R311y564 — this export used to flatten every failure onto the library's
/// former invalid-argument code (-1), which is not a member of that enum at all: -1 is
/// `Z_KEYEXPR_CANON_LONE_DOLLAR_STAR`, a SUCCESS-shaped status describing a
/// keyexpr that merely needs rewriting. So a C program checking why its keyexpr
/// was refused was told "it contains a `$*` chunk" for an empty chunk, a stray
/// `?`, or an unbound `$`.
///
/// The mapping already existed — `layer3_keyexpr_canon.rs` has carried it since
/// R221 to compare wz's Rust canonizer against pico's status codes — so this is
/// the same table finally reaching the C ABI. Found by the dlopen differential
/// in `pico_pure_function_oracle.rs`, which compares the two libraries' EXPORTS
/// rather than wz's Rust function.
fn pico_canon_status(err: &wz_session_core::keyexpr_canon::KeyexprCanonError) -> ZResult {
    use crate::result::{
        Z_KEYEXPR_CANON_CONTAINS_SHARP_OR_QMARK, Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR,
        Z_KEYEXPR_CANON_DOLLAR_AFTER_DOLLAR_OR_STAR, Z_KEYEXPR_CANON_EMPTY_CHUNK,
        Z_KEYEXPR_CANON_STARS_IN_CHUNK,
    };
    use wz_session_core::keyexpr_canon::KeyexprCanonError as E;
    match err {
        E::EmptyChunk => Z_KEYEXPR_CANON_EMPTY_CHUNK,
        E::StarsInChunk => Z_KEYEXPR_CANON_STARS_IN_CHUNK,
        E::DollarAfterDollarOrStar => Z_KEYEXPR_CANON_DOLLAR_AFTER_DOLLAR_OR_STAR,
        E::ContainsSharpOrQmark => Z_KEYEXPR_CANON_CONTAINS_SHARP_OR_QMARK,
        E::ContainsUnboundDollar => Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR,
        // A form past a buffer it is written into, which pico, bounding no key, has no status
        // for: a generic failure is the honest answer rather than one it defines. The in-place
        // canonizer, which bounds nothing, never answers it.
        E::ExceedsCapacity => Z_ERR_GENERIC,
    }
}

/// Canonize `start[..*len]` IN PLACE, writing the new length back (pico
/// `z_keyexpr_canonize`).
///
/// In place is safe because canonization never grows a keyexpr — every rule
/// (`$*` -> `*`, `$*$*` -> `$*`, dropping a `*` after `**`) removes bytes or
/// keeps the count. The buffer is NOT NUL-terminated here; that is
/// [`z_keyexpr_canonize_null_terminated`]'s job, and the split is upstream's.
///
/// # Safety
/// `start` must be null or point at `*len` readable AND writable bytes; `len`
/// must be null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_canonize(start: *mut c_char, len: *mut usize) -> ZResult {
    key_door(
        core::ptr::null_mut(),
        start,
        0,
        len,
        how::CANONIZE | how::LEN_AT,
    )
}

/// Canonize a NUL-terminated buffer in place, re-terminating it (pico
/// `z_keyexpr_canonize_null_terminated`). No text is answered as the empty one, as pico answers it
/// (`vendor/zenoh-pico/src/api/api.c` @ `size_t len = (start != NULL) ? strlen(start) : 0;`).
///
/// # Safety
/// `start` must be null or a valid NUL-terminated, WRITABLE buffer.
#[no_mangle]
pub unsafe extern "C" fn z_keyexpr_canonize_null_terminated(start: *mut c_char) -> ZResult {
    guarded(|| {
        if start.is_null() {
            return crate::result::Z_KEYEXPR_CANON_EMPTY_CHUNK;
        }
        key_from(
            core::ptr::null_mut(),
            start,
            0,
            core::ptr::null_mut(),
            how::CANONIZE | how::NUL,
        )
    })
}

/// Point a view keyexpr at a NUL-terminated string, canonizing it IN PLACE
/// first (pico `z_view_keyexpr_from_str_autocanonize`).
///
/// `name` is `char *`, not `const char *`, in upstream's signature — the
/// canonization mutates the CALLER's buffer, and the view then borrows it.
/// That is why this cannot be a wrapper over the const constructor.
///
/// # Safety
/// `keyexpr` must be valid and writable; `name` must be null or a valid
/// NUL-terminated, WRITABLE buffer that outlives the view.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_from_str_autocanonize(
    keyexpr: *mut z_view_keyexpr_t,
    name: *mut c_char,
) -> ZResult {
    key_door(
        keyexpr.cast(),
        name,
        0,
        core::ptr::null_mut(),
        how::VIEW | how::CANONIZE | how::NUL,
    )
}

/// Point a view keyexpr at an explicitly-sized substring, canonizing it in
/// place and writing the new length back (pico
/// `z_view_keyexpr_from_substr_autocanonize`).
///
/// # Safety
/// `keyexpr` must be valid and writable; `name` must be null or point at
/// `*len` readable AND writable bytes that outlive the view; `len` must be
/// null or valid and writable.
#[no_mangle]
pub unsafe extern "C" fn z_view_keyexpr_from_substr_autocanonize(
    keyexpr: *mut z_view_keyexpr_t,
    name: *mut c_char,
    len: *mut usize,
) -> ZResult {
    key_door(
        keyexpr.cast(),
        name,
        0,
        len,
        how::VIEW | how::CANONIZE | how::LEN_AT,
    )
}

#[cfg(test)]
mod door_reading_tests {
    use super::*;

    /// A view over `text`, made without the checks, so a test can hand a door a key the
    /// checked constructors refuse.
    fn unchecked(text: &core::ffi::CStr) -> z_view_keyexpr_t {
        let mut view = z_view_keyexpr_t {
            _start: core::ptr::null(),
            _len: 0,
            _pad: [0usize; 4],
        };
        // SAFETY: a live view of this frame and a C string that outlives it.
        unsafe { z_view_keyexpr_from_str_unchecked(&mut view, text.as_ptr()) };
        view
    }

    /// The owned checked constructors take only a text in canon form: one that is not is refused
    /// with the `Z_EINVAL` the checked view constructors answer, the destination left null, as
    /// zenoh and zenoh-c refuse it; the same keys in canon form are made. Turned red by `key_make`
    /// keeping a text it was given without the judgement.
    #[test]
    fn the_owned_constructors_refuse_a_text_not_in_canon_form() {
        // SAFETY: owned keys of this frame, each let go of once, and C strings that outlive them.
        unsafe {
            for given in [
                c"zenoh//test",
                c"zenoh/test/",
                c"/zenoh/test",
                c"a/**/*",
                c"a/$*",
            ] {
                let mut view = unchecked(c"x");
                assert_eq!(
                    z_view_keyexpr_from_str(&mut view, given.as_ptr()),
                    Z_EINVAL,
                    "{given:?}: the view refuses it"
                );
                let text = given.to_bytes();
                for by_substr in [false, true] {
                    let mut key = z_owned_keyexpr_t::null_value();
                    let code = if by_substr {
                        z_keyexpr_from_substr(&mut key, text.as_ptr().cast(), text.len())
                    } else {
                        z_keyexpr_from_str(&mut key, given.as_ptr())
                    };
                    assert_eq!(code, Z_EINVAL, "{given:?}");
                    assert!(!z_internal_keyexpr_check(&key), "{given:?}: left null");
                }
            }
            for made in [c"zenoh/test", c"a/*/**", c"demo/$*x"] {
                let mut key = z_owned_keyexpr_t::null_value();
                assert_eq!(
                    z_keyexpr_from_str(&mut key, made.as_ptr()),
                    Z_OK,
                    "{made:?}"
                );
                assert_eq!(
                    keyexpr_str(z_keyexpr_loan(&key)).map(str::as_bytes),
                    Some(made.to_bytes())
                );
                z_keyexpr_drop(z_keyexpr_move(&mut key));
            }
        }
    }

    /// The C string forms of the view constructors judge a text as their substring forms do:
    /// a canon key is viewed whole, one that is not canon is `Z_EINVAL` and no text `Z_ERR_NULL`,
    /// the view left empty by either refusal, and an empty view for the unchecked one. Turned red
    /// by a view emptied only where its text is not checked (`key_from`).
    #[test]
    fn the_string_views_judge_as_the_substring_views() {
        let mut view = unchecked(c"x");
        // SAFETY: a live view of this frame, and C strings that outlive it.
        unsafe {
            assert_eq!(z_view_keyexpr_from_str(&mut view, c"a/b".as_ptr()), Z_OK);
            assert_eq!(view._len, 3);
            assert_eq!(
                z_view_keyexpr_from_str(&mut view, c"a//b".as_ptr()),
                Z_EINVAL
            );
            assert!(z_view_keyexpr_is_empty(&view), "a text not in canon form");
            assert_eq!(z_view_keyexpr_from_str(&mut view, c"a/b".as_ptr()), Z_OK);
            assert_eq!(
                z_view_keyexpr_from_str(&mut view, core::ptr::null()),
                Z_ERR_NULL
            );
            assert!(z_view_keyexpr_is_empty(&view), "no text");
            z_view_keyexpr_from_str_unchecked(&mut view, core::ptr::null());
            assert!(z_view_keyexpr_is_empty(&view));
        }
    }

    /// A key taken out of its loan is the key itself, not a copy: its text lies where it lay, so
    /// nothing of the source is left to let go of, and the source is null. One taken out of a
    /// view's loan is a copy, the text its caller keeps left where it is and the view empty. A null
    /// loan is refused, the key left null. Turned red by an owned key's loan copied (`OWN_KEY` not
    /// written, or not read), whose text no holder is left to free, or by a view's moved, whose
    /// drop would free the caller's text.
    #[test]
    fn a_key_taken_out_of_its_loan_moves_and_one_out_of_a_view_is_copied() {
        // SAFETY: live structs of this frame and a C string that outlives them; each key taken is
        // dropped once.
        unsafe {
            let text = c"demo/taken";
            let mut own = z_owned_keyexpr_t::null_value();
            assert_eq!(z_keyexpr_from_str(&mut own, text.as_ptr()), Z_OK);
            let lies = own._start;
            assert_ne!(lies, text.as_ptr().cast(), "CONTROL: a text of its own");
            let mut taken = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_take_from_loaned(&mut taken, z_keyexpr_loan_mut(&mut own)),
                Z_OK
            );
            assert_eq!((taken._start, taken._len), (lies, text.count_bytes()));
            assert!(!z_internal_keyexpr_check(&own));
            assert_eq!(own._pad, [0; 2]);

            let mut again = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_take_from_loaned(&mut again, z_keyexpr_loan_mut(&mut taken)),
                Z_OK,
                "a key taken is as much its holder's"
            );
            assert_eq!(again._start, lies);

            let mut view = unchecked(text);
            let mut copied = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_take_from_loaned(&mut copied, z_view_keyexpr_loan_mut(&mut view)),
                Z_OK
            );
            assert_ne!(copied._start, text.as_ptr().cast());
            assert_eq!(
                keyexpr_str(z_keyexpr_loan(&copied)).map(str::as_bytes),
                Some(text.to_bytes())
            );
            assert!(z_view_keyexpr_is_empty(&view));

            z_keyexpr_drop(z_keyexpr_move(&mut copied));
            z_keyexpr_drop(z_keyexpr_move(&mut again));
            let mut none = unchecked(text);
            assert_eq!(
                z_keyexpr_take_from_loaned(
                    core::ptr::from_mut(&mut none).cast(),
                    core::ptr::null_mut()
                ),
                Z_ERR_NULL
            );
            assert!(z_view_keyexpr_is_empty(&none), "a refused take leaves null");
        }
    }

    /// A key is read as it is held, whoever made it: where a checked view holds it, one a
    /// zenoh-pico peer's canonizer stops on (`**/c/*`) as any other, one not in canon form that an
    /// unchecked view holds, and a copy of each; no key, and a view emptied, hold no text. Turned
    /// red by a reader that judges the form of the key it reads, or that copies or rewrites it.
    #[test]
    fn a_key_is_read_as_it_is_held() {
        // SAFETY: views and owned keys of this frame, each owned key let go of once, and C strings
        // that outlive them.
        unsafe {
            for (text, canon) in [
                (c"demo/a/**", true),
                (c"**/c/*", true),
                (c"demo//a", false),
                (c"demo/$*", false),
                (c"demo/**/*", false),
            ] {
                let mut view = unchecked(c"x");
                if canon {
                    assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
                } else {
                    view = unchecked(text);
                }
                let read = keyexpr_str(z_view_keyexpr_loan(&view)).expect("a key");
                assert_eq!(read.as_bytes(), text.to_bytes());
                assert_eq!(read.as_ptr(), text.as_ptr().cast(), "read where it lies");
                let mut copy = z_owned_keyexpr_t::null_value();
                assert_eq!(z_keyexpr_clone(&mut copy, z_view_keyexpr_loan(&view)), Z_OK);
                assert_eq!(keyexpr_str(z_keyexpr_loan(&copy)), Some(read));
                z_keyexpr_drop(z_keyexpr_move(&mut copy));
                z_view_keyexpr_empty(&mut view);
                assert_eq!(keyexpr_str(z_view_keyexpr_loan(&view)), None, "emptied");
            }
            assert_eq!(keyexpr_str(core::ptr::null()), None);
        }
    }

    /// Two keys are compared through one reading of both: equal, including, intersecting and
    /// disjoint keys each have their relation, and a key that is absent relates to nothing.
    #[test]
    fn two_keys_are_read_once_and_related_strongest_first() {
        let ab = unchecked(c"a/b");
        let any = unchecked(c"a/**");
        let star_c = unchecked(c"a/*/c");
        let b_star = unchecked(c"a/b/*");
        let other = unchecked(c"z");
        let relation = |l: &z_view_keyexpr_t, r: &z_view_keyexpr_t| {
            // SAFETY: views of this frame.
            unsafe { z_keyexpr_relation_to(z_view_keyexpr_loan(l), z_view_keyexpr_loan(r)) }
        };
        assert_eq!(relation(&ab, &ab), Z_KEYEXPR_INTERSECTION_LEVEL_EQUALS);
        assert_eq!(relation(&any, &ab), Z_KEYEXPR_INTERSECTION_LEVEL_INCLUDES);
        assert_eq!(
            relation(&star_c, &b_star),
            Z_KEYEXPR_INTERSECTION_LEVEL_INTERSECTS
        );
        assert_eq!(relation(&ab, &other), Z_KEYEXPR_INTERSECTION_LEVEL_DISJOINT);
        // SAFETY: a view of this frame and a null pointer.
        unsafe {
            let ab = z_view_keyexpr_loan(&ab);
            assert_eq!(
                z_keyexpr_relation_to(ab, core::ptr::null()),
                Z_KEYEXPR_INTERSECTION_LEVEL_DISJOINT
            );
            assert!(z_keyexpr_equals(ab, ab));
            assert!(!z_keyexpr_equals(ab, core::ptr::null()));
            assert!(z_keyexpr_includes(z_view_keyexpr_loan(&any), ab));
            assert!(!z_keyexpr_includes(ab, z_view_keyexpr_loan(&any)));
            assert!(z_keyexpr_intersects(
                z_view_keyexpr_loan(&star_c),
                z_view_keyexpr_loan(&b_star)
            ));
            assert!(!z_keyexpr_intersects(ab, z_view_keyexpr_loan(&other)));
        }
    }

    /// Each relation door answers its own matcher alone, as it did before the doors were calls
    /// of [`key_pair`]: `z_keyexpr_includes` of two equal keys is the includes matcher's answer,
    /// and `z_keyexpr_intersects` of a key and one it includes is the intersects matcher's, not
    /// the level of a stronger relation; the cascade answers the strongest. Turned red by a door
    /// that asks another relation than its own, or by a cascade that asks out of order.
    #[test]
    fn each_relation_door_asks_its_own_relation() {
        let pairs = [
            (c"a/b", c"a/b"),
            (c"a/**", c"a/b"),
            (c"a/b", c"a/**"),
            (c"a/*/c", c"a/b/*"),
            (c"a/b", c"z"),
        ];
        for (l, r) in pairs {
            let (lv, rv) = (unchecked(l), unchecked(r));
            // SAFETY: views of this frame.
            unsafe {
                let (lk, rk) = (z_view_keyexpr_loan(&lv), z_view_keyexpr_loan(&rv));
                let (a, b) = (
                    keyexpr_str(lk).expect("a key"),
                    keyexpr_str(rk).expect("a key"),
                );
                let includes = wz_session_core::keyexpr_match::keyexpr_includes(a, b);
                let intersects = wz_session_core::keyexpr_match::keyexpr_intersects(a, b);
                assert_eq!(z_keyexpr_equals(lk, rk), a == b, "{l:?} {r:?}");
                assert_eq!(z_keyexpr_includes(lk, rk), includes, "{l:?} {r:?}");
                assert_eq!(z_keyexpr_intersects(lk, rk), intersects, "{l:?} {r:?}");
                let strongest = if a == b {
                    Z_KEYEXPR_INTERSECTION_LEVEL_EQUALS
                } else if includes {
                    Z_KEYEXPR_INTERSECTION_LEVEL_INCLUDES
                } else if intersects {
                    Z_KEYEXPR_INTERSECTION_LEVEL_INTERSECTS
                } else {
                    Z_KEYEXPR_INTERSECTION_LEVEL_DISJOINT
                };
                assert_eq!(z_keyexpr_relation_to(lk, rk), strongest, "{l:?} {r:?}");
            }
        }
        // SAFETY: a view of this frame and a null pointer.
        unsafe {
            let ab = unchecked(c"a/b");
            let ab = z_view_keyexpr_loan(&ab);
            assert!(!z_keyexpr_includes(ab, core::ptr::null()));
            assert!(!z_keyexpr_intersects(core::ptr::null(), ab));
        }
    }
}

#[cfg(test)]
mod key_from_tests {
    use super::*;

    /// Every door [`key_from`] serves.
    #[derive(Clone, Copy, Debug)]
    enum Door {
        ViewStr,
        ViewSubstr,
        ViewStrUnchecked,
        ViewSubstrUnchecked,
        ViewStrAuto,
        ViewSubstrAuto,
        OwnedStr,
        OwnedSubstr,
        OwnedStrAuto,
        OwnedSubstrAuto,
        IsCanon,
        Canonize,
        CanonizeNul,
    }

    /// The texts each door is handed: in canon form; in canon form once rewritten; one no
    /// canonizing makes a key of; not UTF-8; none.
    const TEXTS: [Option<&[u8]>; 5] = [
        Some(b"a/b".as_slice()),
        Some(b"demo/$*/x".as_slice()),
        Some(b"home//temp".as_slice()),
        Some(b"a/\xff".as_slice()),
        None,
    ];

    /// What `door` answered for `text` and left behind: its code (none for a door with no
    /// result); the key its view or owned key holds (`x` for a view left as it was, none for an
    /// empty view or a null key), or the caller's text after a canonizer that succeeded; the
    /// length the door was handed, as the door left it. The text lies in a NUL-terminated buffer
    /// of its own and the view held `x`; `null_out` hands the door no object.
    fn answer(
        door: Door,
        text: Option<&[u8]>,
        null_out: bool,
    ) -> (Option<ZResult>, Option<String>, usize) {
        let mut buffer: Option<Vec<u8>> = text.map(|text| {
            let mut buffer = text.to_vec();
            buffer.push(0);
            buffer
        });
        let at = buffer.as_mut().map_or(core::ptr::null_mut(), |buffer| {
            buffer.as_mut_ptr().cast::<c_char>()
        });
        let mut len = text.map_or(0, <[u8]>::len);
        let mut view = z_view_keyexpr_t {
            _start: b"x".as_ptr(),
            _len: 1,
            _pad: [0usize; 4],
        };
        let mut owned = z_owned_keyexpr_t::null_value();
        let (v, o) = if null_out {
            (core::ptr::null_mut(), core::ptr::null_mut())
        } else {
            (
                core::ptr::addr_of_mut!(view),
                core::ptr::addr_of_mut!(owned),
            )
        };
        // SAFETY: objects of this frame or null, a writable NUL-terminated buffer of this frame
        // or null, and `len` its length.
        let code = unsafe {
            match door {
                Door::ViewStr => Some(z_view_keyexpr_from_str(v, at)),
                Door::ViewSubstr => Some(z_view_keyexpr_from_substr(v, at, len)),
                Door::ViewStrUnchecked => {
                    z_view_keyexpr_from_str_unchecked(v, at);
                    None
                }
                Door::ViewSubstrUnchecked => {
                    z_view_keyexpr_from_substr_unchecked(v, at, len);
                    None
                }
                Door::ViewStrAuto => Some(z_view_keyexpr_from_str_autocanonize(v, at)),
                Door::ViewSubstrAuto => {
                    Some(z_view_keyexpr_from_substr_autocanonize(v, at, &mut len))
                }
                Door::OwnedStr => Some(z_keyexpr_from_str(o, at)),
                Door::OwnedSubstr => Some(z_keyexpr_from_substr(o, at, len)),
                Door::OwnedStrAuto => Some(z_keyexpr_from_str_autocanonize(o, at)),
                Door::OwnedSubstrAuto => Some(z_keyexpr_from_substr_autocanonize(o, at, &mut len)),
                Door::IsCanon => Some(z_keyexpr_is_canon(at, len)),
                Door::Canonize => Some(z_keyexpr_canonize(at, &mut len)),
                Door::CanonizeNul => Some(z_keyexpr_canonize_null_terminated(at)),
            }
        };
        let text_of = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).expect("a key of text");
        let holds = match door {
            Door::ViewStr
            | Door::ViewSubstr
            | Door::ViewStrUnchecked
            | Door::ViewSubstrUnchecked
            | Door::ViewStrAuto
            | Door::ViewSubstrAuto => (!view._start.is_null()).then(|| {
                // SAFETY: a view the door wrote over the buffer of this frame, or the static `x`.
                text_of(unsafe { core::slice::from_raw_parts(view._start, view._len) })
            }),
            Door::OwnedStr | Door::OwnedSubstr | Door::OwnedStrAuto | Door::OwnedSubstrAuto => {
                // SAFETY: an owned key of this frame, let go of once.
                unsafe {
                    z_internal_keyexpr_check(&owned).then(|| {
                        let key = keyexpr_str(z_keyexpr_loan(&owned))
                            .expect("a key of text")
                            .to_owned();
                        z_keyexpr_drop(z_keyexpr_move(&mut owned));
                        key
                    })
                }
            }
            Door::IsCanon => None,
            Door::Canonize => (code == Some(Z_OK)).then(|| {
                text_of(
                    buffer
                        .as_deref()
                        .and_then(|b| b.get(..len))
                        .expect("the form"),
                )
            }),
            Door::CanonizeNul => (code == Some(Z_OK)).then(|| {
                let buffer = buffer.as_deref().expect("a buffer");
                let end = buffer.iter().position(|&b| b == 0).expect("terminated");
                text_of(&buffer[..end])
            }),
        };
        (code, holds, len)
    }

    /// Each door, over each of [`TEXTS`], answers the code, what its object holds and the length it
    /// hands back that its row says. Turned red by an owned constructor that answers a text that is
    /// not UTF-8 as it answers none (`Z_ERR_NULL` in [`key_from`]), by
    /// one door's flags mapped wrong: a checked view that canonizes makes a key of the rewritten
    /// text, an unchecked one that checks refuses it, an owned constructor that reads no length
    /// back leaves it as it was, and a checked view emptied once its text is judged leaves `x`.
    #[test]
    fn every_key_door_answers_as_it_answered_before() {
        const OK: Option<ZResult> = Some(Z_OK);
        const EINVAL: Option<ZResult> = Some(Z_EINVAL);
        const NULL: Option<ZResult> = Some(Z_ERR_NULL);
        const EMPTY_CHUNK: Option<ZResult> = Some(-4);
        const LONE_DOLLAR_STAR: Option<ZResult> = Some(-1);
        type Row = [(Option<ZResult>, Option<&'static str>, usize); 5];
        let refused_view: Row = [
            (OK, Some("a/b"), 3),
            (EINVAL, None, 9),
            (EINVAL, None, 10),
            (EINVAL, None, 3),
            (NULL, None, 0),
        ];
        let unchecked_view: Row = [
            (None, Some("a/b"), 3),
            (None, Some("demo/$*/x"), 9),
            (None, Some("home//temp"), 10),
            (None, None, 3),
            (None, None, 0),
        ];
        let canonized = |len: [usize; 2], no_text: Option<ZResult>| -> Row {
            [
                (OK, Some("a/b"), len[0]),
                (OK, Some("demo/*/x"), len[1]),
                (EMPTY_CHUNK, None, 10),
                (EINVAL, None, 3),
                (no_text, None, 0),
            ]
        };
        let taken_owned: Row = [
            (OK, Some("a/b"), 3),
            (EINVAL, None, 9),
            (EINVAL, None, 10),
            (EINVAL, None, 3),
            (NULL, None, 0),
        ];
        let table: [(Door, Row); 13] = [
            (Door::ViewStr, refused_view),
            (Door::ViewSubstr, refused_view),
            (Door::ViewStrUnchecked, unchecked_view),
            (Door::ViewSubstrUnchecked, unchecked_view),
            (Door::ViewStrAuto, canonized([3, 9], NULL)),
            (Door::ViewSubstrAuto, canonized([3, 8], NULL)),
            (Door::OwnedStr, taken_owned),
            (Door::OwnedSubstr, taken_owned),
            (Door::OwnedStrAuto, canonized([3, 9], NULL)),
            (Door::OwnedSubstrAuto, canonized([3, 8], NULL)),
            (
                Door::IsCanon,
                [
                    (OK, None, 3),
                    (LONE_DOLLAR_STAR, None, 9),
                    (EMPTY_CHUNK, None, 10),
                    (OK, None, 3),
                    (NULL, None, 0),
                ],
            ),
            (Door::Canonize, canonized([3, 8], NULL)),
            (Door::CanonizeNul, canonized([3, 9], EMPTY_CHUNK)),
        ];
        for (door, row) in table {
            for (text, (code, holds, len)) in TEXTS.into_iter().zip(row) {
                let (got_code, got_holds, got_len) = answer(door, text, false);
                assert_eq!(
                    (got_code, got_holds.as_deref(), got_len),
                    (code, holds, len),
                    "{door:?} over {text:?}"
                );
            }
        }
    }

    /// A text in canon form already is written nowhere by the doors that canonize it where it lies,
    /// so one in memory no one writes to, a string literal, is taken. Turned red by a canonizer run
    /// over a text already in canon form (`has(how::CANONIZE)` alone in [`key_from`]), which ends
    /// the run by a signal, or by its NUL written again.
    #[test]
    fn a_literal_in_canon_form_is_canonized_without_a_write() {
        static LITERAL: &core::ffi::CStr = c"demo/example/a";
        let at = LITERAL.as_ptr().cast_mut();
        let mut len = LITERAL.count_bytes();
        let mut view = z_view_keyexpr_t {
            _start: core::ptr::null(),
            _len: 0,
            _pad: [0usize; 4],
        };
        // SAFETY: a view and a length of this frame, and a static text no door is to write.
        unsafe {
            assert_eq!(z_keyexpr_canonize(at, &mut len), Z_OK);
            assert_eq!(z_keyexpr_canonize_null_terminated(at), Z_OK);
            assert_eq!(z_view_keyexpr_from_str_autocanonize(&mut view, at), Z_OK);
            assert_eq!(view._start, at.cast());
            assert_eq!(
                z_view_keyexpr_from_substr_autocanonize(&mut view, at, &mut len),
                Z_OK
            );
        }
        assert_eq!((view._len, len), (14, 14));
    }

    /// A door handed no object answers `Z_ERR_NULL` and writes nothing. One that reads its length
    /// back from a null place answers it too, its view empty, its key null and the caller's text as
    /// it was. Turned red by a door that writes or reads through either pointer before it is
    /// checked, or refuses the length before it empties the view.
    #[test]
    fn a_door_handed_no_object_or_no_length_reads_no_text() {
        for door in [
            Door::ViewStr,
            Door::ViewSubstr,
            Door::ViewStrAuto,
            Door::ViewSubstrAuto,
            Door::OwnedStr,
            Door::OwnedSubstr,
            Door::OwnedStrAuto,
            Door::OwnedSubstrAuto,
        ] {
            assert_eq!(
                answer(door, Some(b"demo/$*/x"), true).0,
                Some(Z_ERR_NULL),
                "{door:?}"
            );
        }
        let mut text = *b"demo/$*/x\0";
        let at = text.as_mut_ptr().cast::<c_char>();
        let x: &[u8] = b"x";
        let mut view = z_view_keyexpr_t {
            _start: x.as_ptr(),
            _len: 1,
            _pad: [0usize; 4],
        };
        let mut owned = z_owned_keyexpr_t::null_value();
        // SAFETY: objects and a writable buffer of this frame, and null lengths.
        unsafe {
            assert_eq!(
                z_view_keyexpr_from_substr_autocanonize(&mut view, at, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert!(z_view_keyexpr_is_empty(&view));
            assert_eq!(
                z_keyexpr_from_substr_autocanonize(&mut owned, at, core::ptr::null_mut()),
                Z_ERR_NULL
            );
            assert!(!z_internal_keyexpr_check(&owned));
            assert_eq!(z_keyexpr_canonize(at, core::ptr::null_mut()), Z_ERR_NULL);
        }
        assert_eq!(&text, b"demo/$*/x\0", "the text as it was");
    }

    /// A text the grammar refuses is answered by `z_keyexpr_is_canon` with zenoh-pico's canon
    /// status for it, as zenoh-pico's door returns its canon walk's status
    /// (`vendor/zenoh-pico/src/api/api.c` @
    /// `z_result_t z_keyexpr_is_canon(const char *start, size_t len) { return _z_keyexpr_is_canon(start, len); }`).
    /// Turned red by the door answering one code for every refusal.
    #[test]
    fn is_canon_answers_picos_status_for_a_text_the_grammar_refuses() {
        use crate::result::{
            Z_KEYEXPR_CANON_CONTAINS_SHARP_OR_QMARK, Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR,
            Z_KEYEXPR_CANON_DOLLAR_AFTER_DOLLAR_OR_STAR, Z_KEYEXPR_CANON_EMPTY_CHUNK,
            Z_KEYEXPR_CANON_STARS_IN_CHUNK,
        };
        for (text, code) in [
            ("a/b", Z_OK),
            ("a//b", Z_KEYEXPR_CANON_EMPTY_CHUNK),
            ("/a", Z_KEYEXPR_CANON_EMPTY_CHUNK),
            ("a/b/", Z_KEYEXPR_CANON_EMPTY_CHUNK),
            ("a*b", Z_KEYEXPR_CANON_STARS_IN_CHUNK),
            ("a$$*", Z_KEYEXPR_CANON_DOLLAR_AFTER_DOLLAR_OR_STAR),
            ("a#b", Z_KEYEXPR_CANON_CONTAINS_SHARP_OR_QMARK),
            ("a$b", Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR),
        ] {
            // SAFETY: the bytes of a literal, read where they lie.
            let got = unsafe { z_keyexpr_is_canon(text.as_ptr().cast(), text.len()) };
            assert_eq!(got, code, "{text}");
        }
    }

    /// A text not in canon form is answered with the status zenoh-pico's walk stops at, read a
    /// chunk at a time from the left (`vendor/zenoh-pico/src/session/keyexpr.c` @
    /// `zp_keyexpr_canon_status_t __zp_canon_prefix(const char *start, size_t *len) {`): the
    /// rewrite its canonizer makes there or the refusal, whichever comes first; and its bytes are
    /// judged as zenoh-pico judges bytes, UTF-8 or not. Turned red by a rewrite answered
    /// `Z_EINVAL`, or by a refusal later in the text answered before a rewrite earlier in it.
    #[test]
    fn is_canon_answers_the_status_picos_walk_stops_at() {
        // zenoh-pico's `zp_keyexpr_canon_status_t` (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h`
        // @ `Z_KEYEXPR_CANON_LONE_DOLLAR_STAR = -1,`).
        const LONE_DOLLAR_STAR: ZResult = -1;
        const SINGLE_STAR_AFTER_DOUBLE_STAR: ZResult = -2;
        const DOUBLE_STAR_AFTER_DOUBLE_STAR: ZResult = -3;
        const EMPTY_CHUNK: ZResult = -4;
        const DOLLAR_AFTER_DOLLAR_OR_STAR: ZResult = -6;
        const SHARP_OR_QMARK: ZResult = -7;
        const UNBOUND_DOLLAR: ZResult = -8;
        for (text, code) in [
            (b"a/$*".as_slice(), LONE_DOLLAR_STAR),
            (b"**/$*", LONE_DOLLAR_STAR),
            (b"a/**/*", SINGLE_STAR_AFTER_DOUBLE_STAR),
            (b"a/**/**", DOUBLE_STAR_AFTER_DOUBLE_STAR),
            (b"a/$*/b#", LONE_DOLLAR_STAR),
            (b"a#/$*", SHARP_OR_QMARK),
            (b"a//$*", EMPTY_CHUNK),
            (b"a/$*/", LONE_DOLLAR_STAR),
            (b"a$*$*", DOLLAR_AFTER_DOLLAR_OR_STAR),
            (b"*/**", Z_OK),
            (b"a/**/bc/*", Z_OK),
            (b"a/\xff", Z_OK),
            // Where zenoh-pico's walk is defective, upstream zenoh's answer (`canon_status`).
            (b"a/#", SHARP_OR_QMARK),
            (b"demo/$/test", UNBOUND_DOLLAR),
            (b"**/a/*", Z_OK),
        ] {
            // SAFETY: the bytes of a literal, read where they lie.
            let got = unsafe { z_keyexpr_is_canon(text.as_ptr().cast(), text.len()) };
            assert_eq!(got, code, "{text:?}");
        }
    }

    /// A text canonized is in canon form, and canonized again it is unchanged, by the in-place
    /// canonizer and by the owned canonizing constructor. Turned red by a walk that is not
    /// idempotent, or by a store that rewrites a form it is handed.
    #[test]
    fn a_text_canonized_twice_is_unchanged_the_second_time() {
        for text in ["a/b", "demo/$*/x", "a/**/*", "a/**/**", "demo/$*x"] {
            let mut once = text.as_bytes().to_vec();
            let mut len = once.len();
            // SAFETY: writable buffers and owned keys of this frame, each key let go of once.
            unsafe {
                assert_eq!(
                    z_keyexpr_canonize(once.as_mut_ptr().cast(), &mut len),
                    Z_OK,
                    "{text}"
                );
                once.truncate(len);
                assert_eq!(
                    z_keyexpr_is_canon(once.as_ptr().cast(), once.len()),
                    Z_OK,
                    "{text}"
                );
                let mut twice = once.clone();
                let mut again = twice.len();
                assert_eq!(
                    z_keyexpr_canonize(twice.as_mut_ptr().cast(), &mut again),
                    Z_OK,
                    "{text}"
                );
                assert_eq!(&twice[..again], &once[..], "{text}");
                let mut key = z_owned_keyexpr_t::null_value();
                let mut owned_len = once.len();
                assert_eq!(
                    z_keyexpr_from_substr_autocanonize(
                        &mut key,
                        once.as_ptr().cast(),
                        &mut owned_len
                    ),
                    Z_OK,
                    "{text}"
                );
                assert_eq!(owned_len, once.len(), "{text}");
                assert_eq!(
                    keyexpr_str(z_keyexpr_loan(&key)).map(str::as_bytes),
                    Some(&once[..]),
                    "{text}"
                );
                z_keyexpr_drop(z_keyexpr_move(&mut key));
            }
        }
    }
}

#[cfg(test)]
mod bound_tests {
    //! The longest key a session's tables hold bounds every key this ABI makes: one past it is a
    //! key the build has no room for, refused as pico's heap refuses one
    //! (`_Z_ERR_SYSTEM_OUT_OF_MEMORY`), with nothing left behind.
    use super::*;
    use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
    use wz_session_core::caps::MAX_KEYEXPR_BYTES;

    /// A canon key of exactly `len` bytes: chunks of `a` under `/`, never ending in one.
    fn key_of(len: usize) -> String {
        let mut key = String::with_capacity(len);
        while key.len() < len {
            key.push(if key.len() % 8 == 7 && key.len() + 1 < len {
                '/'
            } else {
                'a'
            });
        }
        key
    }

    /// An owned key made from `text`, and the code its constructor answered.
    unsafe fn owned(text: &str) -> (ZResult, z_owned_keyexpr_t) {
        let mut key = z_owned_keyexpr_t::null_value();
        let rc = z_keyexpr_from_substr(&mut key, text.as_ptr() as *const c_char, text.len());
        (rc, key)
    }

    /// A key of the bound itself is taken; one byte past it is refused and the destination is
    /// left null.
    #[test]
    fn a_key_one_byte_past_the_bound_is_refused() {
        unsafe {
            let (at, mut key) = owned(&key_of(MAX_KEYEXPR_BYTES));
            assert_eq!(at, Z_OK, "a key of the bound itself is taken");
            z_keyexpr_drop(z_keyexpr_move(&mut key));
            let (past, refused) = owned(&key_of(MAX_KEYEXPR_BYTES + 1));
            assert_eq!(past, Z_ERR_SYSTEM_OUT_OF_MEMORY);
            assert!(
                !z_internal_keyexpr_check(&refused),
                "nothing is left behind"
            );
        }
    }

    /// A join that lands on the bound is made; one byte more is refused, as is a concatenation
    /// that would pass it, each leaving its destination null.
    #[test]
    fn a_join_that_would_pass_the_bound_is_refused() {
        let half = MAX_KEYEXPR_BYTES / 2;
        unsafe {
            let (rc_left, mut left) = owned(&key_of(half));
            let (rc_right, mut right) = owned(&key_of(MAX_KEYEXPR_BYTES - half - 1));
            let (rc_wider, mut wider) = owned(&key_of(MAX_KEYEXPR_BYTES - half));
            assert_eq!((rc_left, rc_right, rc_wider), (Z_OK, Z_OK, Z_OK));

            let mut joined = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_join(&mut joined, z_keyexpr_loan(&left), z_keyexpr_loan(&right)),
                Z_OK,
                "left, the separator and right are the bound exactly"
            );
            z_keyexpr_drop(z_keyexpr_move(&mut joined));

            let mut past = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_join(&mut past, z_keyexpr_loan(&left), z_keyexpr_loan(&wider)),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert!(!z_internal_keyexpr_check(&past), "nothing is left behind");

            let (rc_full, mut full) = owned(&key_of(MAX_KEYEXPR_BYTES));
            assert_eq!(rc_full, Z_OK);
            let tail = "/b";
            let mut concat = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_concat(
                    &mut concat,
                    z_keyexpr_loan(&full),
                    tail.as_ptr() as *const c_char,
                    tail.len(),
                ),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert!(!z_internal_keyexpr_check(&concat), "nothing is left behind");

            for key in [&mut left, &mut right, &mut wider, &mut full] {
                z_keyexpr_drop(z_keyexpr_move(key));
            }
        }
    }

    /// `left` concatenated with `tail`: the code the door answered and the key it made.
    unsafe fn concat(left: &z_owned_keyexpr_t, tail: &str) -> (ZResult, z_owned_keyexpr_t) {
        let mut key = z_owned_keyexpr_t::null_value();
        let rc = z_keyexpr_concat(
            &mut key,
            z_keyexpr_loan(left),
            tail.as_ptr() as *const c_char,
            tail.len(),
        );
        (rc, key)
    }

    /// A concatenation is taken only as it is: a result in canon form is the key, and one that is
    /// not (a `*` after `**`, a lone `$*` chunk) is never rewritten: it is refused with
    /// `Z_EINVAL` and the destination left null, a text past the bound whose form is short
    /// included. A `*` meeting a `*` at the seam is refused even where the result is canon.
    /// Turned red by a concatenation that canonizes its result, that keeps one not in canon form,
    /// or that drops the seam rule.
    #[test]
    fn a_concatenation_is_taken_only_as_it_is() {
        unsafe {
            let (rc, mut ab) = owned("a/b");
            assert_eq!(rc, Z_OK);
            let (rc, mut made) = concat(&ab, "/c");
            assert_eq!(rc, Z_OK, "CONTROL: a canon result is the key");
            assert_eq!(keyexpr_str(z_keyexpr_loan(&made)), Some("a/b/c"));
            z_keyexpr_drop(z_keyexpr_move(&mut made));

            let (rc, mut wild) = owned("a/**");
            assert_eq!(rc, Z_OK);
            for (left, tail, given) in [(&wild, "/*", "a/**/*"), (&ab, "/$*", "a/b/$*")] {
                let (rc, made) = concat(left, tail);
                assert_eq!(rc, Z_EINVAL, "{given} is not canon, and is not rewritten");
                assert!(!z_internal_keyexpr_check(&made), "nothing is left behind");
            }

            let (rc, mut star) = owned("a/*");
            assert_eq!(rc, Z_OK);
            let (rc, refused) = concat(&star, "*/b");
            assert_eq!(rc, Z_EINVAL, "a `*` meets a `*` at the seam");
            assert!(
                !z_internal_keyexpr_check(&refused),
                "nothing is left behind"
            );
            let (rc, mut made) = concat(&star, "/b");
            assert_eq!(rc, Z_OK, "CONTROL: a `*` before a `/` is no seam of stars");
            assert_eq!(keyexpr_str(z_keyexpr_loan(&made)), Some("a/*/b"));
            z_keyexpr_drop(z_keyexpr_move(&mut made));

            // A suffix longer than two keys of the bound whose form is short is not its own form.
            let (rc, mut short) = owned("a");
            assert_eq!(rc, Z_OK);
            let longer = "/**".repeat(3 * MAX_KEYEXPR_BYTES);
            let (rc, refused) = concat(&short, &longer);
            assert_eq!(rc, Z_EINVAL);
            assert!(
                !z_internal_keyexpr_check(&refused),
                "nothing is left behind"
            );

            for key in [&mut ab, &mut wild, &mut star, &mut short] {
                z_keyexpr_drop(z_keyexpr_move(key));
            }
        }
    }

    /// A concatenation is held to the bound: a canon result past it is refused with
    /// `_Z_ERR_SYSTEM_OUT_OF_MEMORY` and the destination left null.
    #[test]
    fn a_concatenation_past_the_bound_is_refused() {
        unsafe {
            let mut concat = z_owned_keyexpr_t::null_value();
            let (rc, mut full) = owned(&key_of(MAX_KEYEXPR_BYTES - 1));
            assert_eq!(rc, Z_OK);
            let past = "/b";
            assert_eq!(
                z_keyexpr_concat(
                    &mut concat,
                    z_keyexpr_loan(&full),
                    past.as_ptr() as *const c_char,
                    past.len(),
                ),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert!(!z_internal_keyexpr_check(&concat), "nothing is left behind");
            z_keyexpr_drop(z_keyexpr_move(&mut full));
        }
    }

    /// A concatenation and a join, one body, refuse what they cannot read as each refused it
    /// alone: no object, and no key on either side, `Z_ERR_NULL`; appended bytes that are not
    /// UTF-8, or none where a length states some, `Z_EINVAL`; each leaving the destination null. A
    /// key of no text is the empty text: joined it makes an empty chunk, refused, and appended to
    /// it a key is that key. Turned red by a join that reads its right key as appended bytes (a
    /// null right key would then be an empty tail, and the join made), by the forms of the two
    /// doors swapped, or by a key of no text refused as no key (`None => return Z_ERR_NULL`).
    #[test]
    fn a_concatenation_and_a_join_refuse_what_they_cannot_read() {
        unsafe {
            let (rc, mut ab) = owned("a/b");
            assert_eq!(rc, Z_OK);
            let c = b"c".as_ptr() as *const c_char;
            assert_eq!(
                z_keyexpr_join(
                    core::ptr::null_mut(),
                    z_keyexpr_loan(&ab),
                    z_keyexpr_loan(&ab)
                ),
                Z_ERR_NULL
            );
            assert_eq!(
                z_keyexpr_concat(core::ptr::null_mut(), z_keyexpr_loan(&ab), c, 1),
                Z_ERR_NULL
            );
            let mut out = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_join(&mut out, z_keyexpr_loan(&ab), core::ptr::null()),
                Z_ERR_NULL,
                "a join's right side is a key, and no key cannot be read"
            );
            assert!(!z_internal_keyexpr_check(&out), "nothing is left behind");
            assert_eq!(
                z_keyexpr_join(&mut out, core::ptr::null(), z_keyexpr_loan(&ab)),
                Z_ERR_NULL
            );
            assert_eq!(
                z_keyexpr_concat(&mut out, core::ptr::null(), c, 1),
                Z_ERR_NULL
            );
            assert_eq!(
                z_keyexpr_concat(&mut out, z_keyexpr_loan(&ab), core::ptr::null(), 1),
                Z_EINVAL,
                "no bytes, and a length of one"
            );
            assert!(!z_internal_keyexpr_check(&out), "nothing is left behind");
            let none = z_owned_keyexpr_t::null_value();
            for (left, right) in [(&none, &ab), (&ab, &none)] {
                assert_eq!(
                    z_keyexpr_join(&mut out, z_keyexpr_loan(left), z_keyexpr_loan(right)),
                    crate::result::Z_KEYEXPR_CANON_EMPTY_CHUNK
                );
                assert!(!z_internal_keyexpr_check(&out), "nothing is left behind");
            }
            assert_eq!(
                z_keyexpr_concat(&mut out, z_keyexpr_loan(&none), c, 1),
                Z_OK
            );
            assert_eq!(keyexpr_str(z_keyexpr_loan(&out)), Some("c"));
            z_keyexpr_drop(z_keyexpr_move(&mut out));
            assert_eq!(z_keyexpr_clone(&mut out, z_keyexpr_loan(&none)), Z_OK);
            assert!(
                !z_internal_keyexpr_check(&out),
                "a copy of a key of no text is one"
            );
            assert_eq!(z_keyexpr_clone(&mut out, core::ptr::null()), Z_ERR_NULL);
            let not_text = [b'/', 0xff];
            assert_eq!(
                z_keyexpr_concat(
                    &mut out,
                    z_keyexpr_loan(&ab),
                    not_text.as_ptr() as *const c_char,
                    not_text.len()
                ),
                Z_EINVAL
            );
            assert!(!z_internal_keyexpr_check(&out), "nothing is left behind");
            assert_eq!(
                z_keyexpr_concat(&mut out, z_keyexpr_loan(&ab), core::ptr::null(), 0),
                Z_OK,
                "CONTROL: a concatenation of nothing is the key"
            );
            assert_eq!(keyexpr_str(z_keyexpr_loan(&out)), Some("a/b"));
            let mut joined = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_join(&mut joined, z_keyexpr_loan(&ab), z_keyexpr_loan(&out)),
                Z_OK,
                "CONTROL: a join puts a separator between its keys"
            );
            assert_eq!(keyexpr_str(z_keyexpr_loan(&joined)), Some("a/b/a/b"));
            for key in [&mut out, &mut joined, &mut ab] {
                z_keyexpr_drop(z_keyexpr_move(key));
            }
        }
    }

    /// The bound is the owned key's, not the view's: a key past it is out of memory for the
    /// owned constructor, while a view of it is made and `z_keyexpr_is_canon` takes it, as
    /// zenoh-pico's walk, which bounds nothing, does, and the key is read as the view holds it, as
    /// zenoh-pico sends a view's text. Turned red by the
    /// view or its reader held to the bound of a stored key.
    #[test]
    fn a_key_past_the_bound_is_refused_only_where_it_is_stored() {
        // One chunk: a key of many is refused for its depth where the build's matcher bounds it.
        let past = "k".repeat(MAX_KEYEXPR_BYTES + 1);
        let mut view = z_view_keyexpr_t {
            _start: core::ptr::null(),
            _len: 0,
            _pad: [0usize; 4],
        };
        // SAFETY: a view and an owned key of this frame, and a text that outlives the view.
        unsafe {
            assert_eq!(
                z_view_keyexpr_from_substr(&mut view, past.as_ptr().cast(), past.len()),
                Z_OK
            );
            assert_eq!(keyexpr_str(z_view_keyexpr_loan(&view)), Some(past.as_str()));
            assert_eq!(
                z_keyexpr_is_canon(past.as_ptr().cast(), past.len()),
                Z_OK,
                "zenoh-pico's walk bounds nothing"
            );
            let (code, key) = owned(&past);
            assert_eq!(code, Z_ERR_SYSTEM_OUT_OF_MEMORY);
            assert!(!z_internal_keyexpr_check(&key));
        }
    }

    /// A key deeper than the matcher relates (`MAX_KEYEXPR_CHUNKS`) is refused where it is made, by
    /// every door that judges its text, in a build whose matcher refuses such a key, with nothing
    /// left behind: taken there, its declaration and its put answer success and reach nobody. A
    /// build whose tables grow relates it, and every door makes it. The CONTROL is a key at the
    /// depth, made by every door in both. Turned red by a door that does not count the chunks, or
    /// by one that counts them in a build that relates them all.
    #[test]
    fn a_key_deeper_than_the_build_relates_is_refused_where_it_is_made() {
        use wz_session_core::keyexpr_match::{MAX_KEYEXPR_CHUNKS, REFUSES_DEEP_KEYS};
        let past = if REFUSES_DEEP_KEYS {
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        } else {
            Z_OK
        };
        for (chunks, code) in [(MAX_KEYEXPR_CHUNKS, Z_OK), (MAX_KEYEXPR_CHUNKS + 1, past)] {
            let deep = ["k"; MAX_KEYEXPR_CHUNKS + 1][..chunks].join("/");
            let (head, last) = deep.split_at(deep.len() - 2);
            // SAFETY: views and owned keys of this frame, each owned key let go of once, and texts
            // that outlive them.
            unsafe {
                let mut view: z_view_keyexpr_t = core::mem::zeroed();
                let at = deep.as_ptr().cast::<c_char>();
                let checked = z_view_keyexpr_from_substr(&mut view, at, deep.len());
                assert_eq!(checked, code, "a checked view of {chunks} chunks");
                assert_eq!(
                    keyexpr_str(z_view_keyexpr_loan(&view)),
                    (code == Z_OK).then_some(deep.as_str())
                );
                let mut text = deep.clone().into_bytes();
                let mut len = text.len();
                let canonized = z_view_keyexpr_from_substr_autocanonize(
                    &mut view,
                    text.as_mut_ptr().cast(),
                    &mut len,
                );
                assert_eq!(canonized, code, "a canonized view of {chunks} chunks");

                let (made, mut key) = owned(&deep);
                assert_eq!(made, code, "an owned key of {chunks} chunks");
                assert_eq!(z_internal_keyexpr_check(&key), code == Z_OK);
                z_keyexpr_drop(z_keyexpr_move(&mut key));

                let (rc_head, mut left) = owned(head);
                let (rc_last, mut right) = owned(&last[1..]);
                assert_eq!((rc_head, rc_last), (Z_OK, Z_OK));
                let mut whole = z_owned_keyexpr_t::null_value();
                let concat = z_keyexpr_concat(
                    &mut whole,
                    z_keyexpr_loan(&left),
                    last.as_ptr().cast(),
                    last.len(),
                );
                assert_eq!(concat, code, "a concatenation of {chunks} chunks");
                assert_eq!(z_internal_keyexpr_check(&whole), code == Z_OK);
                z_keyexpr_drop(z_keyexpr_move(&mut whole));
                let join =
                    z_keyexpr_join(&mut whole, z_keyexpr_loan(&left), z_keyexpr_loan(&right));
                assert_eq!(join, code, "a join of {chunks} chunks");
                assert_eq!(z_internal_keyexpr_check(&whole), code == Z_OK);
                for key in [&mut whole, &mut left, &mut right] {
                    z_keyexpr_drop(z_keyexpr_move(key));
                }
            }
        }
    }

    /// The owned checked constructors judge a text as the body that makes every owned key does,
    /// holding the bound to the key they store: a text in canon form is made, and
    /// a canon text past the bound is `_Z_ERR_SYSTEM_OUT_OF_MEMORY`. A text not in canon form is
    /// `Z_EINVAL` even where it is past the bound and its form is not, as upstream zenoh refuses it.
    /// Each refusal leaves the key null.
    /// Turned red by the constructors taking a text's canonical form for the text
    /// (`KeyParts::Taken` read as `KeyParts::Whole`), or judging the length of the text before
    /// whether it is canon.
    #[test]
    fn an_owned_key_taken_as_it_is_is_judged_where_every_owned_key_is_made() {
        let stem = key_of(MAX_KEYEXPR_BYTES - 10);
        let long = format!("{stem}/**/**/**/**");
        assert!(long.len() > MAX_KEYEXPR_BYTES);
        let past = key_of(MAX_KEYEXPR_BYTES + 1);
        for (text, code) in [
            ("demo/a/**", Z_OK),
            ("demo/**/*", Z_EINVAL),
            ("demo//a", Z_EINVAL),
            (long.as_str(), Z_EINVAL),
            (past.as_str(), Z_ERR_SYSTEM_OUT_OF_MEMORY),
        ] {
            let mut key = z_owned_keyexpr_t::null_value();
            // SAFETY: an owned key of this frame, let go of once, and a text that outlives the call.
            unsafe {
                assert_eq!(
                    z_keyexpr_from_substr(&mut key, text.as_ptr().cast(), text.len()),
                    code,
                    "{text}"
                );
                assert_eq!(z_internal_keyexpr_check(&key), code == Z_OK, "{text}");
                if code == Z_OK {
                    assert_eq!(keyexpr_str(z_keyexpr_loan(&key)), Some(text));
                    z_keyexpr_drop(z_keyexpr_move(&mut key));
                }
            }
        }
    }

    /// The canonizing doors read a text of any length and hold only its form to the bound, as
    /// pico keeps only the form: a text past the bound whose form is under it is a key, its
    /// form's length written back, and is canonized over itself; a form past the bound is refused
    /// by the owned constructor with `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, the destination null and no
    /// length written back, and canonized in place, which bounds nothing. Turned red by a bound judged on the text.
    #[test]
    fn the_canonizing_doors_hold_the_form_to_the_bound_and_not_the_text() {
        let stem = key_of(MAX_KEYEXPR_BYTES - 10);
        let long = format!("{stem}/**/**/**/**");
        assert!(long.len() > MAX_KEYEXPR_BYTES);
        let form = format!("{stem}/**");
        let past = key_of(MAX_KEYEXPR_BYTES + 1);
        unsafe {
            let mut len = long.len();
            let mut key = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_from_substr_autocanonize(
                    &mut key,
                    long.as_ptr() as *const c_char,
                    &mut len
                ),
                Z_OK
            );
            assert_eq!(len, form.len(), "the form's length is written back");
            assert_eq!(keyexpr_str(z_keyexpr_loan(&key)), Some(form.as_str()));
            z_keyexpr_drop(z_keyexpr_move(&mut key));
            let mut text = long.clone().into_bytes();
            let mut len = text.len();
            assert_eq!(
                z_keyexpr_canonize(text.as_mut_ptr() as *mut c_char, &mut len),
                Z_OK
            );
            assert_eq!(&text[..len], form.as_bytes());

            let mut len = past.len();
            assert_eq!(
                z_keyexpr_from_substr_autocanonize(
                    &mut key,
                    past.as_ptr() as *const c_char,
                    &mut len
                ),
                Z_ERR_SYSTEM_OUT_OF_MEMORY
            );
            assert!(!z_internal_keyexpr_check(&key), "nothing is left behind");
            assert_eq!(len, past.len(), "no length is written back");
            let mut text = past.clone().into_bytes();
            let mut len = text.len();
            assert_eq!(
                z_keyexpr_canonize(text.as_mut_ptr() as *mut c_char, &mut len),
                Z_OK
            );
            assert_eq!(
                &text[..len],
                past.as_bytes(),
                "a canon text is its own form"
            );
        }
    }

    /// The string form of the canonizing constructor is the substring form over the string's
    /// length: both canonize alike, the substring form writes the canonical length back, and a
    /// null string is refused with the destination left null.
    #[test]
    fn both_canonizing_constructors_canonize_alike() {
        unsafe {
            let mut by_str = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_from_str_autocanonize(&mut by_str, c"demo/$*/x".as_ptr()),
                Z_OK
            );
            let text = "demo/$*/x";
            let mut len = text.len();
            let mut by_substr = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_from_substr_autocanonize(
                    &mut by_substr,
                    text.as_ptr() as *const c_char,
                    &mut len,
                ),
                Z_OK
            );
            assert_eq!(
                len,
                "demo/*/x".len(),
                "the canonical length is written back"
            );
            assert_eq!(keyexpr_str(z_keyexpr_loan(&by_str)), Some("demo/*/x"));
            assert_eq!(keyexpr_str(z_keyexpr_loan(&by_substr)), Some("demo/*/x"));
            let mut none = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_from_str_autocanonize(&mut none, core::ptr::null()),
                Z_ERR_NULL
            );
            assert!(!z_internal_keyexpr_check(&none));
            z_keyexpr_drop(z_keyexpr_move(&mut by_str));
            z_keyexpr_drop(z_keyexpr_move(&mut by_substr));
        }
    }

    /// A length no object has is refused by every door that is told one, with nothing read: the
    /// length stays as it was and the key made is none. Turned red by a door that reads a text of
    /// that length, past the memory it lies in.
    #[test]
    fn a_length_no_object_has_is_refused_by_every_door_told_one() {
        for told in [isize::MAX as usize + 1, usize::MAX] {
            let mut text = *b"demo/a";
            let at = text.as_mut_ptr().cast::<c_char>();
            let mut len = told;
            let mut owned = z_owned_keyexpr_t::null_value();
            let mut view = z_view_keyexpr_t {
                _start: at.cast(),
                _len: 6,
                _pad: [0; 4],
            };
            // SAFETY: each place is this frame's; a door reads no text of a length it refuses.
            unsafe {
                assert_eq!(z_keyexpr_canonize(at, &mut len), Z_EINVAL);
                assert_eq!(
                    z_keyexpr_from_substr_autocanonize(&mut owned, at, &mut len),
                    Z_EINVAL
                );
                assert!(!z_internal_keyexpr_check(&owned));
                assert_eq!(
                    z_view_keyexpr_from_substr_autocanonize(&mut view, at, &mut len),
                    Z_EINVAL
                );
                assert!(
                    (view._start.is_null(), view._len) == (true, 0),
                    "an empty view"
                );
                assert_eq!(z_keyexpr_from_substr(&mut owned, at, told), Z_EINVAL);
                assert!(!z_internal_keyexpr_check(&owned));
                assert_eq!(z_view_keyexpr_from_substr(&mut view, at, told), Z_EINVAL);
            }
            assert_eq!(len, told, "the length is left as it was");
            assert_eq!(&text, b"demo/a");
        }
    }

    /// Each text no canonizing makes a key of, with the status zenoh-pico's canonize answers for
    /// it (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
    /// `Z_KEYEXPR_CANON_EMPTY_CHUNK = -4,` to `Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR = -8`).
    const REFUSED: [(&str, ZResult); 5] = [
        ("home//temp", -4),
        ("home/foo*bar", -5),
        ("home/$$", -6),
        ("home/foo#bar", -7),
        ("home/foo$bar", -8),
    ];

    /// Every door that canonizes answers a text no canonizing makes a key of with zenoh-pico's
    /// code: the owned canonizing constructor, the join and the in-place canonize with pico's
    /// canonize status for the cause, as pico's do, each leaving its destination null. The
    /// concatenation canonizes nothing and refuses such a text with `Z_EINVAL`.
    /// Turned red by a refusal of any cause folded onto one code, or by the concatenation
    /// answering a canonize status pico's never answers.
    #[test]
    fn every_canon_refusal_answers_picos_code() {
        unsafe {
            let (rc, mut home) = owned("home");
            assert_eq!(rc, Z_OK);
            for (text, status) in REFUSED {
                let mut len = text.len();
                let mut key = z_owned_keyexpr_t::null_value();
                assert_eq!(
                    z_keyexpr_from_substr_autocanonize(
                        &mut key,
                        text.as_ptr() as *const c_char,
                        &mut len,
                    ),
                    status,
                    "autocanonize {text}"
                );
                assert!(
                    !z_internal_keyexpr_check(&key),
                    "{text}: nothing is left behind"
                );

                let mut bytes = text.as_bytes().to_vec();
                let mut len = bytes.len();
                assert_eq!(
                    z_keyexpr_canonize(bytes.as_mut_ptr() as *mut c_char, &mut len),
                    status,
                    "canonize {text}"
                );

                let tail = text
                    .strip_prefix("home")
                    .expect("each text opens with home");
                let concatenated = z_keyexpr_concat(
                    &mut key,
                    z_keyexpr_loan(&home),
                    tail.as_ptr() as *const c_char,
                    tail.len(),
                );
                assert_eq!(concatenated, Z_EINVAL, "concat {text}");
                assert!(
                    !z_internal_keyexpr_check(&key),
                    "{text}: nothing is left behind"
                );

                let right = text
                    .strip_prefix("home/")
                    .expect("each text opens with home/");
                let cright = alloc::ffi::CString::new(right).expect("no NUL");
                let mut view = z_view_keyexpr_t {
                    _start: core::ptr::null(),
                    _len: 0,
                    _pad: [0usize; 4],
                };
                z_view_keyexpr_from_str_unchecked(&mut view, cright.as_ptr());
                assert_eq!(
                    z_keyexpr_join(&mut key, z_keyexpr_loan(&home), z_view_keyexpr_loan(&view)),
                    status,
                    "join {text}"
                );
                assert!(
                    !z_internal_keyexpr_check(&key),
                    "{text}: nothing is left behind"
                );
            }
            z_keyexpr_drop(z_keyexpr_move(&mut home));
        }
    }

    /// The owned canonizing constructor writes no length back on a refusal, and the key it makes
    /// names no declaration. Turned red by a length written back on a refusal.
    #[test]
    fn the_owned_canonizing_constructor_writes_back_only_what_it_made() {
        unsafe {
            for (text, status) in REFUSED {
                let mut len = text.len();
                let mut key = z_owned_keyexpr_t::null_value();
                assert_eq!(
                    z_keyexpr_from_substr_autocanonize(
                        &mut key,
                        text.as_ptr() as *const c_char,
                        &mut len,
                    ),
                    status,
                    "{text}"
                );
                assert!(
                    !z_internal_keyexpr_check(&key),
                    "{text}: nothing is left behind"
                );
                assert_eq!(len, text.len(), "{text}: no length is written back");
            }
            let text = "demo/**/**";
            let mut len = text.len();
            let mut key = z_owned_keyexpr_t::null_value();
            assert_eq!(
                z_keyexpr_from_substr_autocanonize(
                    &mut key,
                    text.as_ptr() as *const c_char,
                    &mut len
                ),
                Z_OK
            );
            assert_eq!(len, "demo/**".len());
            let made = owned_key(&key);
            assert_eq!(made.literal(), "demo/**");
            assert_eq!(
                (made.covers(), made.row_address()),
                (0, None),
                "a literal names no declaration"
            );
            z_keyexpr_drop(z_keyexpr_move(&mut key));
        }
    }
}

#[cfg(test)]
mod key_text_tests {
    //! How a key the session's key arena kept no room for is refused.
    use super::*;

    /// A key past the session's bound and one the arena has no room for are both out of memory, as
    /// a key past pico's heap is, and a closed session's object keeps a copy of its own.
    #[test]
    fn a_key_the_arena_refuses_answers_picos_code() {
        assert_eq!(
            refusal_of(KeyNotHeld::TooLong),
            Some(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
        assert_eq!(
            refusal_of(KeyNotHeld::NoRoom),
            Some(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
        assert_eq!(refusal_of(KeyNotHeld::Closed), None);
    }

    /// A key made with no session is a copy of its own, read and shared as one.
    #[test]
    fn a_key_with_no_session_is_a_copy_of_its_own() {
        let key = DeclaredKeyexpr::made_of(None, "demo/own/key").expect("the test's heap");
        assert!(!key.is_session());
        let shared = key.share().expect("a share");
        assert!(!shared.is_session());
        assert_ne!(
            shared.literal().as_ptr(),
            key.literal().as_ptr(),
            "the share is a copy of its own"
        );
        drop(key);
        assert_eq!(shared.literal(), "demo/own/key");
    }
}

// The cooperative engine, which keeps a key arena: a session the build opens as `z_open` opens it,
// listening on the loopback, its engine the build's own `Engine`. The room a test needs is made by
// filling the session's arena, as a program's own keys fill it, not by a smaller arena.
#[cfg(all(test, feature = "peer"))]
#[cfg(feature = "link-tcp")]
mod arena_key_tests {
    use super::*;
    use crate::session::{
        engine_held, listening_on_loopback, z_close, z_owned_session_t, z_session_drop,
        z_session_loan, z_session_loan_mut, z_session_move,
    };

    /// A session that listens on a port of the loopback, opened as a program opens one, and the
    /// engine it runs on.
    pub(super) fn listening() -> (z_owned_session_t, crate::session::EngineHold) {
        let session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        (session, engine)
    }

    /// An undeclare reads the key before the session, as zenoh-pico's does: a key that carries no
    /// declaration answers `Z_EINVAL` whatever the session, a null session included; a declared
    /// key undeclared through a loan of no session (the one its session's drop emptied) answers
    /// that the session did not make it. The CONTROL is the declared key's undeclare on its own
    /// session. Turned red by an undeclare that resolves the session first (`Z_ERR_NULL` for
    /// both).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn an_undeclare_reads_the_key_before_the_session() {
        // SAFETY: every pointer is to a live value of this frame; each owned key starts zeroed
        // and is moved into one call that consumes it.
        unsafe {
            let (mut session, engine) = listening();
            let text = c"demo/undeclare/order";
            let mut view: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_view_keyexpr_from_str(&mut view, text.as_ptr()), Z_OK);
            let mut plain: z_owned_keyexpr_t = core::mem::zeroed();
            assert_eq!(z_keyexpr_from_str(&mut plain, text.as_ptr()), Z_OK);
            assert_eq!(
                z_undeclare_keyexpr(core::ptr::null(), z_keyexpr_move(&mut plain)),
                Z_EINVAL,
                "a key with no declaration, on a null session"
            );
            let [mut own, mut late, mut kept] = [(); 3].map(|()| {
                let mut declared: z_owned_keyexpr_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_keyexpr(
                        z_session_loan(&session),
                        &mut declared,
                        z_view_keyexpr_loan(&view)
                    ),
                    Z_OK
                );
                declared
            });
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&session), z_keyexpr_move(&mut own)),
                Z_OK,
                "CONTROL: a declared key on its own session"
            );
            assert_eq!(
                crate::session::z_close(
                    crate::session::z_session_loan_mut(&mut session),
                    core::ptr::null()
                ),
                Z_OK
            );
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&session), z_keyexpr_move(&mut late)),
                Z_OK,
                "a declared key once its session's close is over"
            );
            z_session_drop(z_session_move(&mut session));
            assert_eq!(
                z_undeclare_keyexpr(z_session_loan(&session), z_keyexpr_move(&mut kept)),
                Z_ERR_KEYEXPR_DECLARED_ON_ANOTHER_SESSION,
                "a declared key through a loan of no session"
            );
            drop(engine);
        }
    }

    /// A key's undeclaration answers the close it was beside, and not one that was over before it.
    #[test]
    fn a_keys_undeclaration_answers_a_close_that_overtook_it_alone() {
        let answers = |over| {
            [
                Retraction::Retracted,
                Retraction::Unsent,
                Retraction::Closed,
                Retraction::Unknown,
            ]
            .map(|came_to| undeclare_code(came_to, over))
        };
        let beside = [Z_OK, Z_ERR_TRANSPORT_TX_FAILED, Z_ERR_SESSION_CLOSED, Z_OK];
        assert_eq!(answers(false), beside);
        assert_eq!(answers(true), [Z_OK, Z_ERR_TRANSPORT_TX_FAILED, Z_OK, Z_OK]);
    }

    /// The one word of a program's owned struct past the key's five says that the struct holds a key
    /// ([`OWN_KEY`]) wherever one is put in it ([`owned_keyexpr_at`], the one writer of it): over a
    /// struct whose every word held something else, by the writer itself, and by each door that
    /// makes a key (of a text, of a text canonized, a copy, a concatenation, a join, a
    /// declaration), and a door refused leaves the null key, whose words are all zero. So a program that copies or
    /// compares the struct whole reads no word left unwritten. Turned red by the writer putting the
    /// key alone (no write of `_pad[1]`), which leaves the word the struct held.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn every_owned_key_writes_the_word_past_the_key() {
        const SPARE: usize = 5;
        const HELD: usize = 0xA5A5;
        // A struct whose every word holds something a door must write over.
        let held = || {
            // SAFETY: the struct is six words of plain data, any value of which is a struct a door
            // writes over without reading.
            unsafe { core::mem::transmute::<[usize; 6], z_owned_keyexpr_t>([HELD; 6]) }
        };
        let spare = |key: &z_owned_keyexpr_t| {
            // SAFETY: the struct is six words, each written by the door that made it.
            unsafe { core::mem::transmute_copy::<z_owned_keyexpr_t, [usize; 6]>(key)[SPARE] }
        };
        let (session, engine) = listening();
        // SAFETY: every pointer is to a live value of this frame; each key a door made is dropped
        // once, and the session outlives every key declared on it.
        unsafe {
            let mut own = held();
            let made = DeclaredKeyexpr::made_of(None, "demo/spare/own").expect("the test's heap");
            owned_keyexpr_at(&mut own, made);
            assert_eq!(spare(&own), OWN_KEY, "the writer itself");
            assert_eq!(
                owned_key(&own).literal(),
                "demo/spare/own",
                "CONTROL: the key"
            );
            let mut view: z_view_keyexpr_t = core::mem::zeroed();
            assert_eq!(
                z_view_keyexpr_from_str(&mut view, c"demo/spare".as_ptr()),
                Z_OK
            );
            let mut keys = [(); 7].map(|()| held());
            let codes = [
                z_keyexpr_from_str(&mut keys[0], c"demo/spare/a".as_ptr()),
                z_keyexpr_from_str_autocanonize(&mut keys[1], c"demo/**/**".as_ptr()),
                z_keyexpr_clone(&mut keys[2], z_keyexpr_loan(&own)),
                z_keyexpr_concat(&mut keys[3], z_keyexpr_loan(&own), c"/b".as_ptr(), 2),
                z_keyexpr_join(
                    &mut keys[4],
                    z_keyexpr_loan(&own),
                    z_view_keyexpr_loan(&view),
                ),
                z_declare_keyexpr(
                    z_session_loan(&session),
                    &mut keys[5],
                    z_view_keyexpr_loan(&view),
                ),
                z_keyexpr_from_str(&mut keys[6], core::ptr::null()),
            ];
            assert_eq!(
                codes,
                [Z_OK, Z_OK, Z_OK, Z_OK, Z_OK, Z_OK, Z_ERR_NULL],
                "CONTROL: six keys made and one refused"
            );
            for (at, (key, code)) in keys.iter().zip(codes).enumerate() {
                let own = if code == Z_OK { OWN_KEY } else { 0 };
                assert_eq!(spare(key), own, "door {at}");
            }
            for key in &mut keys {
                z_keyexpr_drop(z_keyexpr_move(key));
            }
            z_keyexpr_drop(z_keyexpr_move(&mut own));
        }
        drop(engine);
        close(session);
    }

    /// Close and let go of a session [`listening`] opened.
    pub(super) fn close(mut session: z_owned_session_t) {
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The session's key arena, which the cooperative engine keeps.
    fn keys(engine: &crate::session::EngineHold) -> &dyn SessionKeys {
        crate::session::EngineHold::as_ref(engine)
    }

    /// `text` held in the session's key arena, or why not.
    fn hold(engine: &crate::session::EngineHold, text: &str) -> Result<HeldKey, KeyNotHeld> {
        keys(engine)
            .key(KeyAsk::Hold(text))
            .map(|key| key.expect("a hold answers its key"))
    }

    /// Let go of `key`.
    fn release(engine: &crate::session::EngineHold, key: HeldKey) {
        assert!(matches!(keys(engine).key(KeyAsk::Release(key)), Ok(None)));
    }

    /// A place of the session's key store, which the tests fill: a key the program's objects hold,
    /// a block of the arena. The store is bounded, refuses the one past its bound and gives a place
    /// back with its last holder.
    pub(super) type Place = HeldKey;

    /// A place of the store for `text`, or `None` where the store is at its bound, which is the one
    /// refusal a fill meets.
    fn take(engine: &crate::session::EngineHold, text: &str) -> Option<Place> {
        match hold(engine, text) {
            Ok(key) => Some(key),
            Err(why) => {
                assert_eq!(why, KeyNotHeld::NoRoom, "only the arena's room refuses");
                None
            }
        }
    }

    /// Give `place` back to the store.
    fn give(engine: &crate::session::EngineHold, place: Place) {
        release(engine, place);
    }

    /// Places for keys of `len` bytes, each a text of its own and so a place of its own (a text
    /// the store keeps already is that place shared), taken until the store refuses one more.
    fn fill_with(engine: &crate::session::EngineHold, len: usize) -> Vec<Place> {
        let mut held = Vec::new();
        while let Some(place) = take(engine, &format!("{:0>len$}", held.len())) {
            held.push(place);
        }
        held
    }

    /// Fill the key store with keys of `len` bytes, and what is left past them with the shortest
    /// keys, until no key at all has room; then give back the `room` places of `len` bytes taken
    /// last. The store is left with the room of `room` such keys and none for any other: a key no
    /// longer than `len` takes one of those places or is refused.
    pub(super) fn fill_leaving(
        engine: &crate::session::EngineHold,
        len: usize,
        room: usize,
    ) -> Vec<Place> {
        let mut held = fill_with(engine, len);
        assert!(
            held.len() >= room,
            "the store holds {room} keys of {len} bytes"
        );
        let shortest = fill_with(engine, 1);
        for place in held.split_off(held.len() - room) {
            give(engine, place);
        }
        held.extend(shortest);
        held
    }

    /// Give back every place [`fill_leaving`] took.
    pub(super) fn give_back(engine: &crate::session::EngineHold, held: Vec<Place>) {
        for place in held {
            give(engine, place);
        }
    }

    /// Whether the session's key store has room for one more key of `len` bytes, asked and let go.
    pub(super) fn room_for(engine: &crate::session::EngineHold, len: usize) -> bool {
        match take(engine, &"k".repeat(len)) {
            Some(place) => {
                give(engine, place);
                true
            }
            None => false,
        }
    }

    /// The key store is bounded: filled to its bound it refuses one more key, a place given back is
    /// taken again, and once every place is given back the store holds as many as before. A fill
    /// after the first may hold a few more: where the store's memory is committed in parts as keys
    /// reach it (`commit-rows`), the last block of a part keeps the bytes too few for a block of
    /// their own, and a store reached whole has no such ends. Turned red by a store that takes keys
    /// past its bound (a fill that never ends), or by a place not given back with its holder.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn the_key_store_refuses_one_past_its_bound_and_takes_a_freed_place_again() {
        /// The bytes of each key: long, so few keys fill the store.
        const LEN: usize = 100;
        let (session, engine) = listening();
        let mut held = fill_with(&engine, LEN);
        let bound = held.len();
        assert!(bound >= 2, "the store holds more than one key");
        assert!(!room_for(&engine, LEN), "one past the bound is refused");
        give(&engine, held.pop().expect("a place taken"));
        assert!(
            room_for(&engine, LEN),
            "the place given back is taken again"
        );
        let again = take(&engine, &"a".repeat(LEN)).expect("the freed place");
        assert!(
            !room_for(&engine, LEN),
            "and the store is at its bound again"
        );
        give(&engine, again);
        give_back(&engine, held);
        let refilled = fill_with(&engine, LEN);
        let whole = refilled.len();
        assert!(whole >= bound, "every place came back: {whole} of {bound}");
        give_back(&engine, refilled);
        let refilled = fill_with(&engine, LEN);
        assert_eq!(refilled.len(), whole, "and every place of a store reached");
        give_back(&engine, refilled);
        close(session);
    }

    /// A key the session declares whole and the declaration's own row keep one block between them,
    /// the row finding the key's text in the arena, so with room for two such keys one is left
    /// after it. Its share reads
    /// it after the first holder is gone.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_whole_declaration_and_its_key_take_one_block() {
        let (session, engine) = listening();
        let held = fill_leaving(&engine, 10, 2);
        let key = DeclaredKeyexpr::declare(&engine, "demo/pk/a1", None).expect("declared");
        assert!(key.is_session());
        assert_eq!(key.literal(), "demo/pk/a1");
        assert!(room_for(&engine, 10), "one block is left");
        let shared = key.share().expect("a share");
        drop(key);
        assert_eq!(shared.literal(), "demo/pk/a1", "the share reads the key");
        let second = DeclaredKeyexpr::declare(&engine, "demo/pk/b2", None).expect("the last block");
        assert!(!room_for(&engine, 10), "the two blocks are taken");
        drop((shared, second));
        assert!(room_for(&engine, 10), "and given back with their holders");
        give_back(&engine, held);
        close(session);
    }

    /// A declaration stays as long as any key holds it, each holder one hold of the engine's own
    /// count: a share outlives the key it was made from, the last holder let go retracts it, and a
    /// wire key made from it holds nothing. Turned red by a copy that takes no hold of its own,
    /// which lets the declaration go with the first holder, or by a wire key that takes one (the
    /// block still taken once the last key is dropped).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_declaration_lasts_as_long_as_its_last_holder() {
        let (session, engine) = listening();
        // The arena keeps room for one key of the declared one's length, which the declaration
        // takes: whether its block is back says whether the declaration is.
        let text = "demo/hold/a";
        let held = fill_leaving(&engine, text.len(), 1);
        let key = DeclaredKeyexpr::declare(&engine, text, None).expect("declared");
        assert!(
            !room_for(&engine, text.len()),
            "the declaration takes the last block"
        );
        let shared = key.share().expect("a share");
        {
            // The wire key stands across every let-go below, so whether it holds the declaration
            // is read; a build whose wire key keeps nothing gives it no drop of its own.
            let wire = key.wire(crate::session::EngineHold::as_ref(&engine));
            assert_ne!(wire.mapping_id, 0, "the wire names the declaration");
            drop(key);
            assert!(!room_for(&engine, text.len()), "the share holds it");
            drop(shared);
            assert!(
                room_for(&engine, text.len()),
                "the last holder retracts it and its key's block goes back; the wire key held nothing"
            );
        }
        give_back(&engine, held);
        close(session);
    }

    /// A key's loan names its declaration's row by the row's address, as a copy made through the
    /// loan does; the copy takes its own hold there and keeps the declaration after the key it was
    /// made from is dropped, and the wire names it by the row's id. Turned red by a loan whose
    /// slot 2 is not the row, by a copy that takes no hold (the declaration's block back after the
    /// first drop), or by a wire key that does not read the row's id.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_keys_loan_names_its_row_and_a_copy_holds_it_past_the_original() {
        let (session, engine) = listening();
        let text = "demo/row/a";
        let held = fill_leaving(&engine, text.len(), 1);
        let declared = DeclaredKeyexpr::declare(&engine, text, None).expect("declared");
        let id = declared
            .wire(crate::session::EngineHold::as_ref(&engine))
            .mapping_id;
        let row = declared.row_address();
        assert!(row.is_some(), "a declared key names its row");
        let mut key = z_owned_keyexpr_t::null_value();
        // SAFETY: `key` is a live owned key the store writes over.
        unsafe { owned_keyexpr_at(&mut key, declared) };
        let mut copy = z_owned_keyexpr_t::null_value();
        // SAFETY: `copy` is writable and `key` a live owned key, loaned for the call.
        assert_eq!(
            unsafe { z_keyexpr_clone(&mut copy, z_keyexpr_loan(&key)) },
            Z_OK
        );
        // SAFETY: both are live owned keys, loaned for the reads.
        let slots = unsafe {
            (
                (*z_keyexpr_loan(&key))._handle,
                (*z_keyexpr_loan(&copy))._handle,
            )
        };
        assert_eq!(slots, (row, row), "both name the one row");
        // SAFETY: `key` holds the owned key stored above, moved out once here.
        unsafe { z_keyexpr_drop(z_keyexpr_move(&mut key)) };
        assert!(!room_for(&engine, text.len()), "the copy holds it");
        // SAFETY: `copy` is a live owned key, loaned for the call on the session it names.
        let named = unsafe {
            wire_key_of(
                &*z_keyexpr_loan(&copy),
                crate::session::EngineHold::as_ref(&engine),
            )
        }
        .mapping_id;
        assert_eq!(named, id, "named by the row's id");
        // SAFETY: `copy` holds the owned key cloned above, moved out once here.
        unsafe { z_keyexpr_drop(z_keyexpr_move(&mut copy)) };
        assert!(
            room_for(&engine, text.len()),
            "the last holder retracts it and its key's block goes back"
        );
        give_back(&engine, held);
        close(session);
    }

    /// Every kind of loan is copied through one body: a copy of a kept key's loan reads the text
    /// its declaration's row keeps and takes one count of the declaration at that row; a copy of a view holds no
    /// declaration. A loan lent from an entity's row is copied by the same body
    /// (`crate::pubsub`'s test of a publisher's lent key). Turned red by a copy that declares again
    /// (another row), by a view's copy that holds a declaration, or by a kept key's copy whose text
    /// is a copy of its own.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn every_kind_of_loan_is_copied_through_one_body() {
        let (session, engine) = listening();
        let text = "demo/lent/kinds";
        let declared = DeclaredKeyexpr::declare(&engine, text, None).expect("declared");
        let row = declared.row_address();
        assert!(row.is_some(), "a declared key names its row");
        // SAFETY: the session's table keeps the row in place while a holder holds it, and the
        // test reads the count only while one does.
        let count = unsafe { row.expect("its row").as_ref() }.count();
        let held = count.holds();
        let mut key = z_owned_keyexpr_t::null_value();
        // SAFETY: `key` is a live owned key the store writes over.
        unsafe { owned_keyexpr_at(&mut key, declared) };

        let mut copy = z_owned_keyexpr_t::null_value();
        // SAFETY: `copy` is writable and `key` a live owned key, loaned for the call.
        assert_eq!(
            unsafe { z_keyexpr_clone(&mut copy, z_keyexpr_loan(&key)) },
            Z_OK
        );
        let (kept, copied) = (owned_key(&key), owned_key(&copy));
        assert_eq!(copied.row_address(), row, "the copy declared nothing new");
        assert_eq!(count.holds(), held + 1, "and took one count at the row");
        // A key its declaration covers whole keeps no text of its own, in every form: the key and
        // its copy read the text where the declaration's row keeps it.
        assert!(
            core::ptr::eq(kept.literal().as_ptr(), copied.literal().as_ptr()),
            "the copy reads the row's text"
        );

        let mut view = z_view_keyexpr_t {
            _start: core::ptr::null(),
            _len: 0,
            _pad: [0; 4],
        };
        let mut from_view = z_owned_keyexpr_t::null_value();
        // SAFETY: `view` and `from_view` are writable, and the text outlives the view.
        unsafe {
            assert_eq!(
                z_view_keyexpr_from_substr(&mut view, text.as_ptr().cast(), text.len()),
                Z_OK
            );
            assert_eq!(
                z_keyexpr_clone(&mut from_view, z_view_keyexpr_loan(&view)),
                Z_OK
            );
        }
        assert_eq!(
            count.holds(),
            held + 1,
            "a view's copy holds no declaration"
        );
        let viewed = owned_key(&from_view);
        assert_eq!(viewed.row_address(), None);

        for owned in [&mut from_view, &mut copy, &mut key] {
            // SAFETY: each is a live owned key, moved out once here.
            unsafe { z_keyexpr_drop(z_keyexpr_move(owned)) };
        }
        close(session);
    }

    /// An entity's loan as the session lends it in its row's words, its engine written here, is the
    /// one form of a key: read back as a key whose text is the row's and whose slot 2 is its
    /// declaration's count, named on the wire by that declaration's id, and copied through the
    /// same body as a key the program owns, with one more hold at that count; an entity lent no
    /// declaration is lent a key that names none, read as a key and not as a view. Turned red by
    /// a loan whose slots are not where the key keeps them (the copy takes no hold, or the wire
    /// names no id), or by an owner not written in slot 3 (read as a view, a copy of its own).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_rows_loan_is_read_as_a_key_and_copied_through_the_same_body() {
        use wz_session_core::session_tables::KeyLoan;

        let (session, engine) = listening();
        let shared = crate::session::EngineHold::as_ref(&engine);
        let declared = DeclaredKeyexpr::declare(&engine, "demo/rowloan", None).expect("declared");
        let id = declared.wire(shared).mapping_id;
        assert_ne!(id, 0, "CONTROL: the declaration has an id");
        let row_at = declared.row_address();
        let row = declared.row.expect("a declared key names its row");
        // SAFETY: the declaration's row, which `declared` holds to the end.
        let count = unsafe { row_at.expect("its row").as_ref() }.count();
        let text = "demo/rowloan/**";
        let loan = KeyLoan::zero();
        let held = (row, row_at.expect("its row"));
        // SAFETY: the words stand to the end of the test and no one else writes them; the text is
        // static, the declaration's row stands while `declared` holds it, and the engine while
        // `engine` holds it.
        unsafe {
            loan.lend(text, Some(held));
            loan.own(row_owner(&engine));
        }
        let lent = loan
            .words()
            .as_ptr()
            .cast::<z_loaned_keyexpr_t>()
            .cast_const();
        // SAFETY: the loan is the words written above, live to the end of the block.
        unsafe {
            assert_eq!(keyexpr_str(lent), Some(text), "the row's text");
            assert_eq!(
                (*lent)._handle,
                row_at,
                "slot 2 names the declaration's row"
            );
            assert_eq!(
                wire_key_of(&*lent, shared).mapping_id,
                id,
                "named on the wire by the declaration"
            );
            let holds = count.holds();
            let mut copy = z_owned_keyexpr_t::null_value();
            assert_eq!(z_keyexpr_clone(&mut copy, lent), Z_OK);
            assert_eq!(count.holds(), holds + 1, "the copy holds the declaration");
            assert_eq!(owned_key(&copy).row_address(), row_at, "at its row");
            assert_eq!(owned_key(&copy).literal(), text);
            z_keyexpr_drop(z_keyexpr_move(&mut copy));
            assert_eq!(count.holds(), holds, "the copy gave its hold back");
        }

        let bare = "demo/rowloan-bare";
        let plain = KeyLoan::zero();
        // SAFETY: as above.
        unsafe {
            plain.lend(bare, None);
            plain.own(row_owner(&engine));
        }
        let lent = plain
            .words()
            .as_ptr()
            .cast::<z_loaned_keyexpr_t>()
            .cast_const();
        // SAFETY: as above.
        unsafe {
            assert!(declared_of(lent).is_some(), "a key's form, not a view");
            assert_eq!((*lent)._handle, None, "no declaration named");
            assert_eq!(wire_key_of(&*lent, shared).mapping_id, 0, "named whole");
            let mut copy = z_owned_keyexpr_t::null_value();
            assert_eq!(z_keyexpr_clone(&mut copy, lent), Z_OK);
            assert_eq!(owned_key(&copy).row_address(), None, "the copy holds none");
            assert!(
                owned_key(&copy).is_session(),
                "its text is kept by the session"
            );
            z_keyexpr_drop(z_keyexpr_move(&mut copy));
        }
        drop(declared);
        close(session);
    }

    /// A declared key holds its session's engine through its text and names it through its
    /// declaration: its drop gives the text's hold back, the declaration reaches the session while
    /// it is open and nothing once it is closed, and a key dropped after the close lets go of the
    /// engine all the same. Turned red by a drop that keeps the text's hold, or by a close that
    /// leaves the session reached.
    ///
    /// The session is reached through the process's table of engines, which the engine keeps
    /// only in a build with a reader of it (`wz_engine_rows`, stated by `build.rs`): a build
    /// without it reads the holds alone.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_declared_key_names_its_session_until_the_close_and_lets_its_engine_go() {
        use crate::session::EngineHold;
        let (session, engine) = listening();
        let before = EngineHold::holders(&engine);
        let key = DeclaredKeyexpr::declare(&engine, "demo/counts/a", None).expect("declared");
        assert!(key.is_session());
        assert!(
            EngineHold::holders(&engine) > before,
            "the text holds the engine"
        );
        drop(key);
        assert_eq!(
            EngineHold::holders(&engine),
            before,
            "the drop gave it back"
        );
        let key = DeclaredKeyexpr::declare(&engine, "demo/counts/a", None).expect("declared");
        #[cfg(wz_engine_rows)]
        let named = EngineHold::downgrade(&engine);
        #[cfg(wz_engine_rows)]
        assert!(named.upgrade().is_some(), "open, the session is reached");
        close(session);
        #[cfg(wz_engine_rows)]
        assert!(
            named.upgrade().is_none(),
            "closed, it is reached by nothing"
        );
        drop(key);
        assert_eq!(
            EngineHold::holders(&engine),
            1,
            "the key let go of the engine its text held"
        );
    }

    /// A declared key holds the engine its count lies in once, through its text, and its
    /// declaration is handed that engine, so a copy and a drop reach the count at the row's
    /// address with no reach of the session; a copy made after the close holds no count, so it
    /// reads no row and keeps a text of its own, holding no engine, and the drops after the close
    /// give nothing back and let the engine go. Turned red by a declaration that keeps a hold of
    /// the engine of its own (two holds a key), by a close that leaves the counts (the count still
    /// held), by a copy past the close that names the row's text, or by a drop that keeps the
    /// engine.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_declaration_counts_in_its_texts_engine_and_a_copy_after_the_close_holds_no_count() {
        use crate::session::EngineHold;
        let (session, engine) = listening();
        let before = EngineHold::holders(&engine);
        let key = DeclaredKeyexpr::declare(&engine, "demo/closed/decl", None).expect("declared");
        assert!(key.is_session());
        assert_eq!(
            EngineHold::holders(&engine),
            before + 1,
            "the text holds the engine, and the declaration none of its own"
        );
        // SAFETY: the engine stands while the test holds it, and neither the close nor a hold
        // given back after it removes the row.
        let count = unsafe { key.row_address().expect("its row").as_ref() }.count();
        assert_ne!(count.holds(), 0, "CONTROL: open, the key's hold is counted");
        close(session);
        assert_eq!(count.holds(), 0, "the close retracted the count");
        let held = EngineHold::holders(&engine);
        let copy = key.share().expect("a copy past the close");
        assert_eq!(
            copy.row_address(),
            None,
            "the copy holds no declaration's row"
        );
        assert_eq!(count.holds(), 0, "and took no count");
        assert!(
            !copy.is_session(),
            "a copy that holds no count reads no row: its text is a copy of its own"
        );
        assert_eq!(copy.literal(), key.literal());
        assert_eq!(EngineHold::holders(&engine), held, "and it holds no engine");
        drop(copy);
        drop(key);
        assert_eq!(count.holds(), 0, "the key's drop gave nothing back");
        assert_eq!(
            EngineHold::holders(&engine),
            1,
            "the key let go of the engine its text held"
        );
    }

    /// A key named for a message sent once holds nothing: the declaration goes with the last key
    /// that holds it while the named one still stands, and is dropped giving nothing back. Turned
    /// red by a named key that takes a hold, which keeps the declaration past its last holder.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_wire_key_holds_no_declaration() {
        let (session, engine) = listening();
        let text = "demo/hold/named";
        let held = fill_leaving(&engine, text.len(), 1);
        let key = DeclaredKeyexpr::declare(&engine, text, None).expect("declared");
        {
            // The named key stands across the key's let-go, so whether it holds the declaration
            // is read; a build whose wire key keeps nothing gives it no drop of its own.
            let named = key.wire(crate::session::EngineHold::as_ref(&engine));
            assert_ne!(named.mapping_id, 0, "the key names the declaration");
            drop(key);
            assert!(
                room_for(&engine, text.len()),
                "the named key held nothing, so the declaration went with the key"
            );
        }
        give_back(&engine, held);
        close(session);
    }

    /// Keys declared and let go of, many times past the room the arena has left, each take the
    /// block the one before gave back.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn declarations_past_the_arena_take_the_blocks_given_back() {
        let (session, engine) = listening();
        let held = fill_leaving(&engine, 10, 1);
        for round in 0..10 {
            let text = format!("demo/pk/c{round}");
            let key = DeclaredKeyexpr::declare(&engine, &text, None).expect("the block given back");
            assert_eq!(key.literal(), text);
        }
        assert!(
            room_for(&engine, 10),
            "every declaration went, and its block with it"
        );
        give_back(&engine, held);
        close(session);
    }

    /// A share of a key declared whole is one more holder of its declaration, and reads the text
    /// where the declaration's row keeps it. Turned red by a share that drops the declaration (the
    /// count, the row) or keeps a text of its own.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_share_of_a_key_holds_its_block_and_its_declaration() {
        let (session, engine) = listening();
        let key = DeclaredKeyexpr::declare(&engine, "demo/ext/own", None).expect("room");
        // SAFETY: the declaration's row stands while `key` holds it, to the end of the test.
        let count = unsafe { key.row_address().expect("its row").as_ref() }.count();
        let holds = count.holds();
        let copy = key.share().expect("a share");
        assert!(copy.is_session());
        // The key is declared whole, so the share, in every form, reads the row's text.
        assert_eq!(
            copy.literal().as_ptr(),
            key.literal().as_ptr(),
            "the row's text"
        );
        assert_eq!(
            copy.row_address(),
            key.row_address(),
            "at the declaration's row"
        );
        assert_eq!(
            Some(count.holds()),
            holds.checked_add(1),
            "the copy holds the declaration"
        );
        drop(copy);
        assert_eq!(count.holds(), holds, "the copy gave its hold back");
        drop(key);
        close(session);
    }

    /// A copy of a key its declaration covers whole takes nothing of the heap: its text is the
    /// row's, which the copy's hold keeps. Turned red by a copy that keeps a text of its own.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_copy_of_a_whole_key_takes_nothing_of_the_heap() {
        let (session, engine) = listening();
        let key = DeclaredKeyexpr::declare(&engine, "demo/whole/copy", None).expect("declared");
        let copy = crate::test_heap::refused(|| key.share()).expect("a copy with the heap refused");
        assert_eq!(copy.literal(), "demo/whole/copy");
        assert_eq!(
            copy.row_address(),
            key.row_address(),
            "the copy holds the row"
        );
        drop((copy, key));
        close(session);
    }

    /// A key its declaration covers in part (a key extended from a declared one) keeps
    /// a text of its own, and its copy holds the declaration and reads the whole key. The control
    /// of the text a key covered whole does not keep.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_key_covered_in_part_keeps_its_text_and_its_copy_holds_the_row() {
        let (session, engine) = listening();
        let start = DeclaredKeyexpr::declare(&engine, "demo/part", None).expect("declared");
        let key = DeclaredKeyexpr::made_of(Some(&start), "demo/part/**").expect("extended");
        drop(start);
        assert_eq!(key.covers(), "demo/part".len());
        // SAFETY: the declaration's row stands while `key` holds it, to the end of the test.
        let count = unsafe { key.row_address().expect("its row").as_ref() }.count();
        let holds = count.holds();
        let copy = key.share().expect("a copy");
        assert_eq!(copy.literal(), "demo/part/**");
        assert_eq!(copy.row_address(), key.row_address());
        assert_eq!(
            Some(count.holds()),
            holds.checked_add(1),
            "the copy holds the row"
        );
        drop((copy, key));
        close(session);
    }

    /// A key placed in a session's own memory keeps its text alone, a share of the arena's block
    /// that holds none of its declaration, and a placed hold keeps one count of the declaration
    /// and no text; each gives back what it holds as it goes, and neither counts the engine. A key
    /// of no session is placed as an empty text of its own.
    ///
    /// Turned red by a placed key that takes a hold of the declaration (a count past the
    /// key's), a placed hold that takes none or keeps it past its drop, or either counting the
    /// engine.
    #[cfg(feature = "advanced")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_placed_key_keeps_its_text_and_a_placed_hold_its_declaration() {
        use crate::session::EngineHold;
        let (session, engine) = listening();
        let key = DeclaredKeyexpr::declare(&engine, "demo/placed", None).expect("declared");
        // SAFETY: the declaration's row stands while `key` holds it, to the end of the test.
        let count = unsafe { key.row_address().expect("its row").as_ref() }.count();
        let holds = count.holds();
        let engines = EngineHold::holders(&engine);
        // SAFETY: let go of below, before the engine `engine` holds goes.
        let text = unsafe { PlacedKey::of(Some(&key)) }.expect("a placed text");
        assert_eq!(text.literal(), "demo/placed");
        assert_eq!(count.holds(), holds, "the text holds no declaration");
        // SAFETY: as above.
        let hold = unsafe { PlacedHold::of(&key) }.expect("a placed hold");
        assert_eq!(
            Some(count.holds()),
            holds.checked_add(1),
            "the hold holds one"
        );
        assert_eq!(
            EngineHold::holders(&engine),
            engines,
            "neither counts the engine"
        );
        drop(hold);
        assert_eq!(count.holds(), holds, "the hold went back");
        drop(text);
        assert_eq!(count.holds(), holds);
        // SAFETY: a text of no session reaches no engine.
        let none = unsafe { PlacedKey::of(None) }.expect("an empty text");
        assert_eq!(none.literal(), "");
        drop((none, key));
        close(session);
    }

    /// A publisher's request declares its whole key, whose one hold the record of its write filter
    /// takes over: one hold while the filter stands, the record's, and the declaration goes with
    /// the filter. A caller's declaration of the whole key is named, not declared again, and the
    /// record takes a hold of its own beside the caller's, given back with the filter.
    ///
    /// Turned red by a record that takes a hold of its own beside the handed one (a count of two),
    /// one that does not take it over (the declaration left after the filter), or a caller's
    /// declaration declared again (another id).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_publishers_request_leaves_its_filter_the_one_hold_of_its_whole_key() {
        use wz_capi_port::SessionApi as _;
        use wz_session_core::session_tables::own_key::{KeyStated, OwnPrefix};
        let (session, engine) = listening();
        let declare = |held| {
            let key = KeyStated {
                cut: OwnPrefix::Whole,
                held,
                retracts: false,
                announced: false,
                gated: true,
                needs_link: false,
                owner: core::ptr::null(),
            };
            let mut filter = core::mem::MaybeUninit::uninit();
            let ask = crate::write_filter::filter_ask(
                wz_session_core::WhatAmI::Peer,
                wz_session_core::session_tables::Plane::Subscribers,
                (0, 0),
                None,
                None,
                false,
                &mut filter,
            );
            let links = wz_session_core::link_restriction::EntityLinks::ANY;
            engine
                .declare_row("demo/hand/pub", key, links, ask)
                .expect("declared")
        };
        let (row, loan) = declare(None);
        // SAFETY: the words are the filter's record's loan, laid out as a key's, written as the
        // record was made, and read before the filter is undeclared below.
        let lent = unsafe { &*loan.as_ptr().cast::<DeclaredKeyexpr>() };
        let mapping = lent
            .facts()
            .expect("the record holds its own declaration")
            .id();
        assert_eq!(lent.covers(), "demo/hand/pub".len(), "the whole key");
        // SAFETY: the declaration's row stands while the record holds it, which it does until the
        // filter is undeclared below, after the last read of the count.
        let count = unsafe { lent.row_address().expect("its row").as_ref() }.count();
        assert_eq!(count.holds(), 1, "the record's one hold, the key step's");
        engine.undeclare_entity(row);
        let again = engine
            .acquire_keyexpr("demo/hand/pub")
            .expect("room for a declaration");
        // SAFETY: the hold was taken of `engine`, which stands for the read.
        let again_id = unsafe { again.mapping_id() };
        assert_ne!(again_id, mapping, "the declaration went with the filter");
        again.release(crate::session::EngineHold::as_ref(&engine));

        let program = DeclaredKeyexpr::declare(&engine, "demo/hand/pub", None).expect("room");
        let held = program
            .held_on(&engine, RowLinks::ANY)
            .expect("declared on this session");
        // SAFETY: the declaration's row stands while `program` holds it, to the end of the test.
        let count = unsafe { program.row_address().expect("its row").as_ref() }.count();
        let holds = count.holds();
        let (row, loan) = declare(Some(held));
        // SAFETY: as above: the record's loan, read while the filter stands.
        let named_lent = unsafe { &*loan.as_ptr().cast::<DeclaredKeyexpr>() };
        assert_eq!(
            named_lent.facts().map(|facts| facts.id()),
            Some(held.declaration.id),
            "the caller's declaration"
        );
        assert_eq!(
            count.holds(),
            holds + 1,
            "the record's hold beside the caller's"
        );
        engine.undeclare_entity(row);
        assert_eq!(count.holds(), holds, "the record's hold given back");
        drop(program);
        drop(engine);
        close(session);
    }

    /// A declared key names its declaration to a declaring request on its own session: the
    /// declaration its wire names, and the bytes of the key it covers.
    ///
    /// Turned red by a `held_on` that names another declaration than the key's, or the wrong
    /// length, which would have a request take a declaration that does not cover its prefix.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_declared_key_names_its_declaration_and_its_cover_to_a_request() {
        let (session, engine) = listening();
        let program = DeclaredKeyexpr::declare(&engine, "demo/kd/held", None).expect("room");
        let held = program
            .held_on(&engine, RowLinks::ANY)
            .expect("declared on this session");
        assert_eq!(
            held.declaration.id,
            program
                .wire(crate::session::EngineHold::as_ref(&engine))
                .mapping_id
        );
        assert_ne!(held.declaration.id, 0, "a declaration names an id");
        assert_eq!(held.prefix_len, "demo/kd/held".len());
        drop(program);
        drop(engine);
        close(session);
    }

    /// A subscriber's request leaves the session's record the one hold of its own declaration:
    /// the hold the engine's key step took, which the record took over, so the declaration's count
    /// is one while the subscriber stands, and the declaration goes with it.
    ///
    /// Turned red by a key step whose hold the record does not take over (a count of two, and the
    /// declaration left after the undeclaration), or by one that gives it back while the
    /// subscriber stands (the declaration gone at once).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_subscribers_request_leaves_its_record_the_one_hold_of_its_own_key() {
        use wz_capi_port::SessionApi as _;
        let (session, engine) = listening();
        let closure = crate::ffi::CClosure::uncounted(core::ptr::null_mut(), None, None);
        let sink = crate::pubsub::subscriber_sink(closure, None);
        let key = wz_session_core::session_tables::own_key::KeyStated {
            cut: wz_capi_port::OwnPrefix::NonWild,
            held: None,
            retracts: true,
            announced: true,
            gated: true,
            needs_link: false,
            owner: core::ptr::null(),
        };
        let origin = wz_session_core::locality::Locality::Any;
        let mut order = Some(crate::session::Order::subscriber(origin, sink));
        let (subscriber, loan) = engine
            .declare_row(
                "demo/hand/**",
                key,
                wz_session_core::link_restriction::EntityLinks::ANY,
                crate::session::RowAsk::Listener(&mut order),
            )
            .expect("declared");
        // SAFETY: the words are the record's loan, laid out as a key's, written as the record was
        // made, and read before the subscriber is undeclared below.
        let lent = unsafe { &*loan.as_ptr().cast::<DeclaredKeyexpr>() };
        let mapping = lent
            .facts()
            .expect("the record holds its own declaration")
            .id();
        assert_eq!(lent.covers(), "demo/hand".len(), "the key's non-wild start");
        // SAFETY: the declaration's row stands while the record holds it, which it does until the
        // subscriber is undeclared below, after the last read of the count.
        let count = unsafe { lent.row_address().expect("its row").as_ref() }.count();
        assert_eq!(count.holds(), 1, "the record's one hold, the key step's");
        engine.undeclare_entity(subscriber);
        let again = engine
            .acquire_keyexpr("demo/hand")
            .expect("room for a declaration");
        // SAFETY: the hold was taken of `engine`, which stands for the read.
        let again_id = unsafe { again.mapping_id() };
        assert_ne!(
            again_id, mapping,
            "the declaration went with the subscriber"
        );
        again.release(crate::session::EngineHold::as_ref(&engine));
        drop(engine);
        close(session);
    }

    /// A key past the session's `MAX_KEYEXPR_BYTES` is one it has no room for; after the close a
    /// key is a copy of its own, and one held from before still reads.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_key_too_long_has_no_room_and_a_closed_sessions_key_is_a_copy() {
        let (mut session, engine) = listening();
        let longest = wz_session_core::caps::MAX_KEYEXPR_BYTES;
        assert_eq!(
            DeclaredKeyexpr::keeping(Some(&engine), KeyHold::NONE, &"k".repeat(longest + 1)).err(),
            Some(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
        let held =
            DeclaredKeyexpr::keeping(Some(&engine), KeyHold::NONE, "demo/a").expect("a short key");
        assert!(held.is_session());
        // SAFETY: the session is live and owned here.
        let closed = unsafe { z_close(z_session_loan_mut(&mut session), core::ptr::null()) };
        assert_eq!(closed, Z_OK);
        let copy = DeclaredKeyexpr::keeping(Some(&engine), KeyHold::NONE, "demo/b")
            .expect("a copy of its own");
        assert!(!copy.is_session());
        assert_eq!(held.share().expect("a share").literal(), "demo/a");
        close(session);
    }
}

// The one test of a key's hold across threads, apart from the unit tests above: a thread of the
// host is its subject.
#[cfg(all(test, feature = "peer", feature = "multi-thread"))]
#[cfg(feature = "link-tcp")]
mod arena_key_thread_tests {
    use super::arena_key_tests::{close, fill_leaving, give_back, listening, room_for};
    use super::DeclaredKeyexpr;

    /// The invariant a key covered whole reads its text by: a row whose count holds a hold is
    /// neither removed nor taken again. A copy reads its text while another thread undeclares the
    /// key it was copied from and declares keys of the same length into the room a removed row
    /// would give back; the copy's text never changes, no such declaration finds room, and the
    /// row's count is the copy's alone after. Turned red by a row removed while a copy's hold
    /// counts it: another key's bytes read through the copy, or a declaration taking the place.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on a free port of the host's loopback, which it reads from \
                  /proc and claims through files, and isolation keeps both from the interpreter"
    )]
    fn a_copys_text_stands_while_another_thread_lets_its_original_go() {
        /// What the other thread is handed: the key it lets go of and the engine it declares on.
        struct Handed(DeclaredKeyexpr, crate::session::EngineHold);
        // SAFETY: the key's hold is given back at its row's atomic count or under the session's
        // lock, and its text under that lock; the engine is shared by its own count.
        unsafe impl Send for Handed {}

        let (session, engine) = listening();
        let text = "demo/thr/aa";
        let held = fill_leaving(&engine, text.len(), 1);
        let key = DeclaredKeyexpr::declare(&engine, text, None).expect("the last place");
        let copy = key.share().expect("a copy");
        // SAFETY: the copy holds the row until it is dropped below, after the last read.
        let count = unsafe { copy.row_address().expect("its row").as_ref() }.count();
        let handed = Handed(key, engine.clone());
        let other = std::thread::spawn(move || {
            // Moved whole: a pattern over the captured value would capture its fields apart, past
            // the type that says they may go.
            let handed = handed;
            let Handed(key, engine) = handed;
            drop(key);
            let mut taken = 0_usize;
            for round in 0..64 {
                let next = format!("demo/thr/{round:02}");
                if let Ok(declared) = DeclaredKeyexpr::declare(&engine, &next, None) {
                    taken += 1;
                    drop(declared);
                }
            }
            taken
        });
        while !other.is_finished() {
            assert_eq!(copy.literal(), text, "the copy's text stands");
        }
        let taken = other.join().expect("the other thread ends");
        assert_eq!(copy.literal(), text);
        assert_eq!(taken, 0, "no place came back while the copy held the row");
        assert_eq!(count.holds(), 1, "the copy's hold alone counts the row");
        drop(copy);
        assert!(
            room_for(&engine, text.len()),
            "the last holder gave the place back"
        );
        give_back(&engine, held);
        close(session);
    }
}
