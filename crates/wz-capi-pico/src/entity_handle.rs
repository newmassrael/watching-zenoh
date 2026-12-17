// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The C handle of an entity the session keeps a row of: the entity's owned block holds a count of
//! its session's engine and the row, and nothing else. What the entity is (its key, its id, its
//! callback) lies in the session's row and is read there; the key a door lends lies in the row's
//! own words ([`KeyLoan`](wz_session_core::session_tables::KeyLoan)), written once as the entity
//! is declared. No place of the session's arena is taken for the entity beside its row, and one
//! body lets every kind go ([`release_entity_handle`]).

use wz_capi_port::{EntityRow, KeyView};

use crate::abi::z_loaned_keyexpr_t;
use crate::session::EngineHold;

/// What an entity's owned C block holds: a count of its session's engine, first, so the block's
/// first word is never null while the entity stands and a block of zero bits is null, and the row
/// of the session's tables the entity is.
#[repr(C)]
pub(crate) struct EntityHandle {
    engine: EngineHold,
    row: BlockWord,
}

/// A 64-bit word of an engine (a row's, a listener's id) as a handle in a C block keeps it: two
/// 32-bit halves, so the word asks no more alignment than the engine's count beside it. A `u64`
/// is aligned to 8 bytes on 32-bit Windows, which would pad a handle of a 4-byte count and a word
/// to 16 bytes, past the 12 of zenoh-pico's smallest block there (three pointers); as halves the
/// handle is 12 bytes on 32-bit targets and 16 on 64-bit ones, as a `u64` made it there.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct BlockWord([u32; 2]);

impl BlockWord {
    /// The word `bits`, kept as its halves.
    pub(crate) const fn new(bits: u64) -> Self {
        Self([bits as u32, (bits >> 32) as u32])
    }

    /// The word kept.
    pub(crate) const fn get(self) -> u64 {
        (self.0[0] as u64) | ((self.0[1] as u64) << 32)
    }
}

impl EntityHandle {
    /// The handle of the entity `row` of `engine`'s session, the key its declaration lent
    /// (`key`) written as the loan in the row's own words: one more count of the engine, for the
    /// block. A key the declaration lent none of (an entity gone before its declaration returned)
    /// leaves the loan's words zero, which read as an empty key.
    pub(crate) fn declared(engine: &EngineHold, row: EntityRow, key: KeyView) -> Self {
        if !key.is_absent() {
            if let Some(words) = engine.entity_key_loan(row) {
                // SAFETY: the words lie in the row, which stands while the entity does, and no one
                // reads them before the handle is handed out; the count this handle takes keeps
                // the engine the loan names standing while the loan is lent.
                unsafe { crate::keyexpr::write_row_loan(words, key, engine) };
            }
        }
        Self::keyless(engine, row)
    }

    /// The handle of the entity `row` of `engine`'s session, of a kind that lends no key (a
    /// token, whose key no door asks for): one more count of the engine, for the block.
    pub(crate) fn keyless(engine: &EngineHold, row: EntityRow) -> Self {
        Self {
            engine: EngineHold::clone(engine),
            row: BlockWord::new(row.bits()),
        }
    }

    /// The session's engine: read by the entity id door (`unstable-api`), the set read back
    /// (`link-set-reads`) and the tests.
    #[cfg(any(
        feature = "unstable-api",
        feature = "link-set-reads",
        all(test, feature = "peer", feature = "link-tcp")
    ))]
    pub(crate) fn engine(&self) -> &EngineHold {
        &self.engine
    }

    /// The entity's row: read by the entity id door (`unstable-api`), the set read back
    /// (`link-set-reads`) and the tests.
    #[cfg(any(
        feature = "unstable-api",
        feature = "link-set-reads",
        all(test, feature = "peer", feature = "link-tcp")
    ))]
    pub(crate) fn row(&self) -> EntityRow {
        EntityRow::from_bits(self.row.get())
    }

    /// The loan of the entity's key, where the row keeps it: null once the entity is retracted or
    /// its session closed, as a closed session keeps no row.
    pub(crate) fn key_loan(&self) -> *const z_loaned_keyexpr_t {
        self.engine
            .entity_key_loan(EntityRow::from_bits(self.row.get()))
            .map_or(core::ptr::null(), |words| {
                words.as_ptr().cast_const().cast()
            })
    }
}

/// The handle the owned or loaned block at `block` holds; `None` for a null pointer and a null
/// block.
///
/// # Safety
/// `block` is null or an entity's owned or loaned block, whose handle stands while it is
/// borrowed.
pub(crate) unsafe fn entity_of<'a>(block: *const core::ffi::c_void) -> Option<&'a EntityHandle> {
    if block.is_null() || block.cast::<*const u8>().read().is_null() {
        return None;
    }
    // SAFETY: the caller's: a live block holds a handle, its first word not null.
    Some(unsafe { &*block.cast::<EntityHandle>() })
}

/// What a door that tells the peers one entity's declaration asks of the entity's engine: the
/// count of links told, or why none.
#[cfg(any(feature = "redeclare", feature = "replay-cache"))]
pub(crate) type Telling =
    fn(&EngineHold, EntityRow) -> Result<usize, wz_capi_port::RedeclareRefusal>;

/// The one body of the doors that tell the peers the declaration of one entity, whose block
/// `loaned` is: what `tell` asks of its engine, as a result code ([`told_code`]). `Z_ERR_NULL` for a
/// null block, or one whose entity was undeclared through its handle.
///
/// # Safety
/// `loaned` is null or a live loaned subscriber, queryable or liveliness token of this library.
#[cfg(any(feature = "redeclare", feature = "replay-cache"))]
#[inline(never)]
pub(crate) unsafe fn tell_entity(
    loaned: *const core::ffi::c_void,
    tell: Telling,
) -> crate::result::ZResult {
    // SAFETY: the caller's.
    let Some(handle) = (unsafe { entity_of(loaned) }) else {
        return crate::result::Z_ERR_NULL;
    };
    told_code(tell(handle.engine(), handle.row()))
}

/// The result code of a telling: the count of links told (`Z_OK` for none), or why none.
#[cfg(any(feature = "redeclare", feature = "replay-cache"))]
pub(crate) fn told_code(
    told: Result<usize, wz_capi_port::RedeclareRefusal>,
) -> crate::result::ZResult {
    use crate::result::{
        ZResult, ZEXT_ERR_UNSUPPORTED, Z_ERR_ENTITY_UNKNOWN, Z_ERR_SESSION_CLOSED,
    };
    use wz_capi_port::RedeclareRefusal;
    match told {
        Ok(links) => ZResult::try_from(links).unwrap_or(ZResult::MAX),
        Err(RedeclareRefusal::Closed) => Z_ERR_SESSION_CLOSED,
        Err(RedeclareRefusal::Unsupported) => ZEXT_ERR_UNSUPPORTED,
        Err(RedeclareRefusal::Undeclared) => Z_ERR_ENTITY_UNKNOWN,
    }
}

/// The one release of every entity kind's block: the entity undeclared, which returns once its
/// callback has been let go of as the engine's undeclaration does, and the block's count of the
/// engine given back. The caller nulls the block after ([`crate::abi::obj_retire`]). Answers as
/// the kind's undeclaration door does in zenoh-pico, which the row's word tells
/// ([`undeclare_code`]).
///
/// # Safety
/// `block` is an entity's owned block holding a live handle, let go of once, here.
// Out of line: `obj_retire` calls it for every entity kind, and an undeclaration expanded there
// would grow the one body every family's drop shares.
#[inline(never)]
pub(crate) unsafe fn release_entity_handle(block: *mut u8) -> crate::result::ZResult {
    // SAFETY: the caller's: the block holds a live handle, read out once and not used after.
    let handle = unsafe { block.cast::<EntityHandle>().read() };
    let row = EntityRow::from_bits(handle.row.get());
    undeclare_code(row, handle.engine.undeclare_entity(row))
}

/// The code the undeclaration of the entity `row` names answers for what it found: `Z_OK`
/// whatever it found for a matching listener, whose row carries a listener's tag on either engine
/// (`EntityRow::of_matching`) and whose removal from its filter zenoh-pico answers nothing of
/// (`vendor/zenoh-pico/src/net/matching.c` @ `_z_write_filter_ctx_remove_callback`); what it
/// found for every other kind ([`retraction_code`]).
pub(crate) fn undeclare_code(
    row: EntityRow,
    found: wz_capi_port::Retraction,
) -> crate::result::ZResult {
    if row.as_matching().is_some() {
        crate::result::Z_OK
    } else {
        retraction_code(found)
    }
}

/// The code an undeclaration answers for what it found, zenoh-pico's: an entity a close had ended
/// is `Z_ERR_SESSION_CLOSED`, as its undeclaration answers on a session no longer open
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `return _Z_ERR_SESSION_CLOSED;`), and one the
/// session holds no row of is `Z_ERR_ENTITY_UNKNOWN`.
pub(crate) fn retraction_code(found: wz_capi_port::Retraction) -> crate::result::ZResult {
    match found {
        wz_capi_port::Retraction::Retracted => crate::result::Z_OK,
        wz_capi_port::Retraction::Closed => crate::result::Z_ERR_SESSION_CLOSED,
        wz_capi_port::Retraction::Unknown => crate::result::Z_ERR_ENTITY_UNKNOWN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A matching listener's row answers `Z_OK` for every finding, and an entity's and a
    /// declaration watch's each finding's own code. Turned red by `undeclare_code` reading the
    /// tag of another kind as a listener's, or a listener's as any other.
    #[test]
    fn a_listeners_row_answers_ok_and_any_other_what_it_found() {
        use wz_capi_port::Retraction;
        for found in [
            Retraction::Retracted,
            Retraction::Closed,
            Retraction::Unknown,
        ] {
            assert_eq!(
                undeclare_code(EntityRow::of_matching(7), found),
                crate::result::Z_OK
            );
            assert_eq!(
                undeclare_code(EntityRow::by_id(7), found),
                retraction_code(found)
            );
            assert_eq!(
                undeclare_code(EntityRow::of_decl_watch(7), found),
                retraction_code(found)
            );
        }
        assert_ne!(
            retraction_code(Retraction::Closed),
            crate::result::Z_OK,
            "CONTROL: a finding the two rules answer apart"
        );
    }

    /// Each finding of an undeclaration answers its own code, a closed session's apart from an
    /// unknown entity's.
    #[test]
    fn an_undeclaration_answers_the_code_of_what_it_found() {
        use wz_capi_port::Retraction;
        assert_eq!(retraction_code(Retraction::Retracted), crate::result::Z_OK);
        assert_eq!(
            retraction_code(Retraction::Closed),
            crate::result::Z_ERR_SESSION_CLOSED
        );
        assert_eq!(
            retraction_code(Retraction::Unknown),
            crate::result::Z_ERR_ENTITY_UNKNOWN
        );
    }

    /// A handle leads with its engine, so the families' null check reads it in the block's first
    /// word, and fits the smallest block of a kind it is written into.
    #[test]
    fn a_handle_leads_with_its_engine_and_fits_its_blocks() {
        assert_eq!(core::mem::offset_of!(EntityHandle, engine), 0);
        assert!(
            core::mem::size_of::<EntityHandle>()
                <= core::mem::size_of::<crate::pubsub::z_owned_subscriber_t>()
        );
        #[cfg(feature = "queryable")]
        assert!(
            core::mem::size_of::<EntityHandle>()
                <= core::mem::size_of::<crate::query::z_owned_queryable_t>()
        );
        #[cfg(feature = "liveliness")]
        assert!(
            core::mem::size_of::<EntityHandle>()
                <= core::mem::size_of::<crate::liveliness::z_owned_liveliness_token_t>()
        );
        assert!(
            core::mem::size_of::<EntityHandle>()
                <= core::mem::size_of::<crate::matching::z_owned_matching_listener_t>()
        );
    }

    /// A null pointer and a block of zero bits name no entity.
    #[test]
    fn a_null_block_names_no_entity() {
        let zero = [0usize; 4];
        // SAFETY: a null pointer, then a block of this frame.
        unsafe {
            assert!(entity_of(core::ptr::null()).is_none());
            assert!(entity_of(zero.as_ptr().cast()).is_none());
        }
    }

    /// A subscriber declared on an open session, through its door, with a closure that calls
    /// nothing, on `key`; the code its door answered.
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    fn declare_subscriber(
        session: &crate::session::z_owned_session_t,
        out: &mut crate::pubsub::z_owned_subscriber_t,
        key: &str,
    ) -> crate::result::ZResult {
        use crate::pubsub::{
            z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_owned_closure_sample_t,
        };
        let caller = z_loaned_keyexpr_t::borrowed(key.as_ptr(), key.len());
        // SAFETY: every pointer is to a live value of this frame; the closure calls nothing.
        unsafe {
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, None, None, core::ptr::null_mut()),
                crate::result::Z_OK
            );
            z_declare_subscriber(
                crate::session::z_session_loan(session),
                out,
                &caller,
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            )
        }
    }

    /// A subscriber's block holds its handle: the session's engine, one count of it, and the row
    /// the session keeps of the subscription; letting the block go undeclares the row once, gives
    /// the count back and leaves the block null, and a second drop of the null block does nothing.
    /// The CONTROL is the session's count of its engine before the declaration. Turned red by a
    /// release that does not undeclare (the row stands), one that keeps the count, or one that
    /// reaches the engine again for a null block.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_handle_names_its_row_and_its_release_undeclares_it_once() {
        use crate::pubsub::{
            z_owned_subscriber_t, z_subscriber_drop, z_subscriber_loan, z_subscriber_move,
        };
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let engine = engine_held(
            unsafe { session_handle(z_session_loan(&session)) }.expect("an open session"),
        )
        .clone();
        let before = EngineHold::holders(&engine);
        // SAFETY: an owned subscriber of zero bits is null.
        let mut owned: z_owned_subscriber_t = unsafe { core::mem::zeroed() };
        assert_eq!(
            declare_subscriber(&session, &mut owned, "demo/handle/row"),
            crate::result::Z_OK
        );
        // SAFETY: the block is this frame's, and holds the handle until it is let go of below.
        let handle = unsafe { entity_of(z_subscriber_loan(&owned).cast()) }.expect("declared");
        let row = handle.row();
        assert!(
            EngineHold::ptr_eq(handle.engine(), &engine),
            "the session's engine"
        );
        assert!(engine.entity_id_of(row).is_some(), "the row stands");
        assert_eq!(
            EngineHold::holders(&engine),
            before + 1,
            "the block holds one count of the engine"
        );
        // SAFETY: the subscriber declared above, let go of once here, then its null block again.
        unsafe {
            z_subscriber_drop(z_subscriber_move(&mut owned));
            assert!(
                engine.entity_id_of(row).is_none(),
                "its release undeclared it"
            );
            assert_eq!(
                EngineHold::holders(&engine),
                before,
                "and gave its count back"
            );
            assert!(
                entity_of(z_subscriber_loan(&owned).cast()).is_none(),
                "the block is null"
            );
            z_subscriber_drop(z_subscriber_move(&mut owned));
        }
        assert_eq!(
            EngineHold::holders(&engine),
            before,
            "a null block lets nothing go"
        );
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A declaration its door refuses leaves the caller's block null, whatever it held: the door
    /// nulls it first and writes a handle only for an entity declared. Turned red by a handle
    /// written for a refusal, or a block left as it was. The refusal is the outbound key gate's,
    /// which a session holds its keys to only where its `outbound-key-canon` policy is on, so the
    /// session is opened under it; a build without the gate has none to make.
    #[cfg(all(
        feature = "peer",
        feature = "outbound-key-canon",
        feature = "config-policy"
    ))]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_refused_declaration_leaves_the_block_null() {
        use crate::session::{listening_on_loopback_with, z_session_drop, z_session_move};

        let mut session = listening_on_loopback_with(|config| {
            // SAFETY: the config is live and lent mutably for the call.
            let stated = unsafe {
                crate::config_policy::zext_config_set_policy(
                    config,
                    c"outbound-key-canon".as_ptr(),
                    c"on".as_ptr(),
                )
            };
            assert_eq!(stated, crate::result::Z_OK, "on is in the gate's domain");
        });
        // SAFETY: any bits are a block the door overwrites.
        let mut owned: crate::pubsub::z_owned_subscriber_t =
            unsafe { core::mem::transmute([0xAAusize; 4]) };
        assert_ne!(
            declare_subscriber(&session, &mut owned, "demo//not/canon"),
            crate::result::Z_OK,
            "CONTROL: a key not in canon form is refused"
        );
        // SAFETY: the block is this frame's.
        let words: [usize; 4] = unsafe { core::mem::transmute(owned) };
        assert_eq!(words, [0; 4], "the refused block is null");
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The key a subscriber lends lies in its row's own words, as its declaration lent it, and
    /// stands while the row does: the loan is where the engine keeps the row's words and reads the
    /// key, and once the subscriber is let go of its null block lends nothing. Turned red by a loan
    /// written anywhere but the row, or a loan lent past its entity.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_key_loan_stands_while_its_row_does() {
        use crate::pubsub::{
            z_owned_subscriber_t, z_subscriber_drop, z_subscriber_loan, z_subscriber_move,
        };
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move, z_subscriber_keyexpr,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let engine = engine_held(
            unsafe { session_handle(z_session_loan(&session)) }.expect("an open session"),
        )
        .clone();
        // SAFETY: an owned subscriber of zero bits is null.
        let mut owned: z_owned_subscriber_t = unsafe { core::mem::zeroed() };
        let key = "demo/handle/loan";
        assert_eq!(
            declare_subscriber(&session, &mut owned, key),
            crate::result::Z_OK
        );
        // SAFETY: the block holds the subscriber until it is let go of below; the loan stands
        // while it does.
        unsafe {
            let loaned = z_subscriber_loan(&owned);
            let row = entity_of(loaned.cast()).expect("declared").row();
            let lent = z_subscriber_keyexpr(loaned);
            assert_eq!(
                lent.cast::<usize>(),
                engine
                    .entity_key_loan(row)
                    .expect("the row's words")
                    .as_ptr()
                    .cast::<usize>()
                    .cast_const(),
                "the loan lies in the row's words"
            );
            assert_eq!(crate::keyexpr::keyexpr_str(lent), Some(key));
            z_subscriber_drop(z_subscriber_move(&mut owned));
            assert!(engine.entity_key_loan(row).is_none(), "the row went");
            assert!(
                z_subscriber_keyexpr(z_subscriber_loan(&owned)).is_null(),
                "a null block lends nothing"
            );
        }
        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }
}
