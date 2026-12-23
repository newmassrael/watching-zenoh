// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The C handle of an entity the session keeps a row of: the entity's owned block holds its
//! session's engine weakly and the row, and for a publisher and a querier the loan of their key in
//! the row's words ([`crate::write_filter::WriteFilter`]), which every write and get reads with no
//! lookup. The block keeps the engine standing no
//! longer than the session's own holders do: an entity kept past its session's last holder reaches
//! no engine, and its doors answer a session closed, as zenoh-pico's entity holds its session
//! (`vendor/zenoh-pico/include/zenoh-pico/net/subscribe.h` @ `_z_session_weak_t _zn;`). What the entity is (its key, its id, its
//! callback) lies in the session's row and is read there; the key a door lends lies in the row's
//! own words ([`KeyLoan`](wz_session_core::session_tables::KeyLoan)), written once as the entity
//! is declared. No place of the session's arena is taken for the entity beside its row, and one
//! body lets every kind go ([`release_entity_handle`]).

use wz_capi_port::EntityRow;
use wz_session_core::session_tables::{DeclaredRow, DeclaredTable};

use crate::abi::z_loaned_keyexpr_t;
use crate::session::{EngineHold, EngineWeak};

/// What an entity's owned C block holds: a weak hold of its session's engine, first, so the
/// block's first word is never null while the entity stands and a block of zero bits is null, and
/// the entity, whose first word is its row of the session's tables: the row alone, or a write
/// filter's with the loan of its key ([`crate::write_filter::FilterHandle`]).
#[repr(C)]
pub(crate) struct EntityHandle<T = BlockWord> {
    engine: EngineWeak,
    entity: T,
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

impl<T> EntityHandle<T> {
    /// The handle of `entity` of `engine`'s session: a weak hold of the engine, for the block.
    pub(crate) fn of(engine: &EngineHold, entity: T) -> Self {
        Self {
            engine: EngineHold::weak(engine),
            entity,
        }
    }

    /// A holder of the session's engine for the length of a door's call, while one of the
    /// session's holders is left: `None` once the last let go. Every door of an entity reaches its
    /// session through it.
    pub(crate) fn engine(&self) -> Option<EngineHold> {
        self.engine.hold()
    }

    /// The entity.
    pub(crate) fn entity(&self) -> &T {
        &self.entity
    }

    /// The entity, its block's hold of the engine let go of: a composite keeps the entity beside
    /// what it adds, and its own block holds the engine.
    #[cfg(any(
        feature = "advanced",
        all(test, feature = "peer", feature = "link-tcp")
    ))]
    pub(crate) fn into_entity(self) -> T {
        self.entity
    }
}

impl EntityHandle {
    /// The handle of the entity `row` of `engine`'s session, the engine written as the owner of
    /// the loan of its key the session wrote in the row's own words: a weak hold of the engine, for
    /// the block. An entity gone before its declaration returned has no row, and nothing is written.
    pub(crate) fn declared(engine: &EngineHold, row: EntityRow) -> Self {
        if let Some(words) = engine.entity_key_loan(row) {
            // SAFETY: the words lie in the row, which stands while the entity and its session do,
            // and no one reads them before the handle is handed out; the loan is lent no longer
            // than the row stands, as zenoh-pico lends an entity's key from its session's record
            // (`vendor/zenoh-pico/src/api/api.c` @ `Retrieve keyexpr from session`).
            unsafe { crate::keyexpr::write_row_owner(words, engine) };
        }
        Self::keyless(engine, row)
    }

    /// The handle of the entity `row` of `engine`'s session, of a kind that lends no key (a
    /// token, whose key no door asks for): a weak hold of the engine, for the block.
    pub(crate) fn keyless(engine: &EngineHold, row: EntityRow) -> Self {
        Self::of(engine, BlockWord::new(row.bits()))
    }

    /// The entity's row: read by the entity id door (`unstable-api`), the set read back
    /// (`link-set-reads`) and the tests.
    #[cfg(any(
        feature = "unstable-api",
        feature = "link-set-reads",
        all(test, feature = "peer", feature = "link-tcp")
    ))]
    pub(crate) fn row(&self) -> EntityRow {
        EntityRow::from_bits(self.entity.get())
    }

    /// The loan of the entity's key, where the row keeps it: null once the entity is retracted or
    /// its session closed, as a closed session keeps no row, and once its session is gone.
    pub(crate) fn key_loan(&self) -> *const z_loaned_keyexpr_t {
        self.engine()
            .and_then(|engine| engine.entity_key_loan(EntityRow::from_bits(self.entity.get())))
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
    // SAFETY: the caller's.
    unsafe { handle_at(block) }
}

/// [`entity_of`] of a block that holds the handle of a `T`.
///
/// # Safety
/// As [`entity_of`]'s, for a block of an entity whose handle is an `EntityHandle<T>`.
pub(crate) unsafe fn handle_at<'a, T>(
    block: *const core::ffi::c_void,
) -> Option<&'a EntityHandle<T>> {
    if block.is_null() || block.cast::<*const u8>().read().is_null() {
        return None;
    }
    // SAFETY: the caller's: a live block holds a handle, its first word not null.
    Some(unsafe { &*block.cast::<EntityHandle<T>>() })
}

/// The one release of every entity kind's block, whatever its handle keeps past its row: the entity
/// undeclared, which returns once its
/// callback has been let go of as the engine's undeclaration does, and the block's weak hold of
/// the engine given back. An entity whose session is gone was let go of with it, and is answered
/// as one a close ended. The caller nulls the block after ([`crate::abi::obj_retire`]). Answers as
/// the kind's undeclaration door does in zenoh-pico, which the row's word tells
/// ([`undeclare_code`]).
///
/// # Safety
/// `block` is an entity's owned block holding a live handle, let go of once, here.
// Out of line: `obj_retire` calls it for every entity kind, and an undeclaration expanded there
// would grow the one body every family's drop shares.
#[inline(never)]
pub(crate) unsafe fn release_entity_handle(block: *mut u8) -> crate::result::ZResult {
    // SAFETY: the caller's: the block holds a live handle, its engine and its row read out once and
    // not used after; a write filter's keeps its key's loan past them, which nothing lets go of.
    let handle = unsafe { block.cast::<EntityHandle>().read() };
    let row = EntityRow::from_bits(handle.entity.get());
    let found = handle
        .engine()
        .map_or(wz_capi_port::Retraction::Closed, |engine| {
            engine.undeclare_entity(row)
        });
    undeclare_code(row, found)
}

/// The code the undeclaration of the entity `row` names answers for what it found: `Z_OK`
/// whatever it found for a matching listener, whose row carries a listener's tag on either engine
/// (`EntityRow::of_matching`) and whose removal from its filter zenoh-pico answers nothing of
/// (`vendor/zenoh-pico/src/net/matching.c` @ `_z_write_filter_ctx_remove_callback`), and for a
/// publisher and a querier, whose row is their write filter's and whose undeclaration asks nothing
/// of its session (`vendor/zenoh-pico/src/net/primitives.c` @
/// `_z_write_filter_clear(&pub->_filter);`); what it found for every other kind
/// ([`retraction_code`]).
pub(crate) fn undeclare_code(
    row: EntityRow,
    found: wz_capi_port::Retraction,
) -> crate::result::ZResult {
    let filter = DeclaredRow::in_word(row.bits())
        .is_some_and(|(named, _)| named.table == DeclaredTable::Interests);
    if filter || row.as_matching().is_some() {
        crate::result::Z_OK
    } else {
        retraction_code(found)
    }
}

/// The code an undeclaration answers for what it found, zenoh-pico's: an entity a close had ended
/// is `Z_ERR_SESSION_CLOSED`, as its undeclaration answers on a session no longer open
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `return _Z_ERR_SESSION_CLOSED;`), one the
/// session holds no row of is `Z_ERR_ENTITY_UNKNOWN`, and one ended whose retraction its link did
/// not take is `Z_ERR_TRANSPORT_TX_FAILED`, as its undeclaration answers a send that failed
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `ret = _Z_ERR_TRANSPORT_TX_FAILED;`).
pub(crate) fn retraction_code(found: wz_capi_port::Retraction) -> crate::result::ZResult {
    match found {
        wz_capi_port::Retraction::Retracted => crate::result::Z_OK,
        wz_capi_port::Retraction::Unsent => crate::result::Z_ERR_TRANSPORT_TX_FAILED,
        wz_capi_port::Retraction::Closed => crate::result::Z_ERR_SESSION_CLOSED,
        wz_capi_port::Retraction::Unknown => crate::result::Z_ERR_ENTITY_UNKNOWN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::session_tables::ENTITY_WORD_TABLE_SHIFT;

    /// A matching listener's row and a write filter's answer `Z_OK` for every finding, and an
    /// entity's and a declaration watch's each finding's own code. Turned red by `undeclare_code`
    /// reading the tag of another kind as a listener's or a filter's, or either as any other.
    #[test]
    fn a_listeners_and_a_filters_row_answer_ok_and_any_other_what_it_found() {
        let of = |table: DeclaredTable| {
            EntityRow::from_bits(u64::from(table as u8) << ENTITY_WORD_TABLE_SHIFT | 1 << 16 | 1)
        };
        use wz_capi_port::Retraction;
        for found in [
            Retraction::Retracted,
            Retraction::Unsent,
            Retraction::Closed,
            Retraction::Unknown,
        ] {
            assert_eq!(
                undeclare_code(EntityRow::of_matching(7), found),
                crate::result::Z_OK
            );
            assert_eq!(
                undeclare_code(of(DeclaredTable::Interests), found),
                crate::result::Z_OK
            );
            assert_eq!(
                undeclare_code(of(DeclaredTable::Subscribers), found),
                retraction_code(found)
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
    /// unknown entity's, and a retraction its link did not take as zenoh-pico's send that failed.
    #[test]
    fn an_undeclaration_answers_the_code_of_what_it_found() {
        use wz_capi_port::Retraction;
        assert_eq!(retraction_code(Retraction::Retracted), crate::result::Z_OK);
        assert_eq!(
            retraction_code(Retraction::Unsent),
            crate::result::Z_ERR_TRANSPORT_TX_FAILED
        );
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

    /// A subscriber's block holds its handle: the session's engine, held weakly, and the row the
    /// session keeps of the subscription; letting the block go undeclares the row once and leaves
    /// the block null, and a second drop of the null block does nothing. The count of the engine is
    /// the session's alone throughout. Turned red by a release that does not undeclare (the row
    /// stands), a block that keeps a count of the engine, or a release that reaches the engine
    /// again for a null block.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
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
            EngineHold::ptr_eq(&handle.engine().expect("its session stands"), &engine),
            "the session's engine"
        );
        assert!(engine.entity_id_of(row).is_some(), "the row stands");
        assert_eq!(
            EngineHold::holders(&engine),
            before,
            "the block holds no count of the engine"
        );
        // SAFETY: the subscriber declared above, let go of once here, then its null block again.
        unsafe {
            z_subscriber_drop(z_subscriber_move(&mut owned));
            assert!(
                engine.entity_id_of(row).is_none(),
                "its release undeclared it"
            );
            assert_eq!(EngineHold::holders(&engine), before, "and keeps none after");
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

    /// An entity kept past its session's last holder keeps none of the engine standing: the
    /// session's drop drops the engine, the block still holds its handle, which reaches no engine,
    /// lends no key, and its undeclaration answers the session closed, as zenoh-pico's answers an
    /// entity whose session is gone (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `return _Z_ERR_SESSION_CLOSED;`), and leaves the block null. The CONTROL is the key the
    /// subscriber lends while its session stands. Turned red by a block that holds a count of the
    /// engine (the engine outlives the session's drop), or a release that reaches a gone engine.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn an_entity_kept_past_its_session_keeps_none_of_its_engine() {
        use crate::pubsub::{
            z_owned_subscriber_t, z_subscriber_loan, z_subscriber_move, z_undeclare_subscriber,
        };
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move, z_subscriber_keyexpr,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let engine = EngineHold::weak(engine_held(
            unsafe { session_handle(z_session_loan(&session)) }.expect("an open session"),
        ));
        // SAFETY: an owned subscriber of zero bits is null.
        let mut owned: z_owned_subscriber_t = unsafe { core::mem::zeroed() };
        assert_eq!(
            declare_subscriber(&session, &mut owned, "demo/handle/past"),
            crate::result::Z_OK
        );
        // SAFETY: the block is this frame's, and holds the handle until it is let go of below.
        unsafe {
            assert!(
                !z_subscriber_keyexpr(z_subscriber_loan(&owned)).is_null(),
                "CONTROL: the subscriber lends its key while its session stands"
            );
            let declared = entity_of(z_subscriber_loan(&owned).cast()).expect("declared");
            assert_eq!(
                EngineWeak::as_ptr(&declared.engine),
                EngineWeak::as_ptr(&engine),
                "CONTROL: the block names the session's engine"
            );
            z_session_drop(z_session_move(&mut session));
            assert!(
                engine.hold().is_none(),
                "the session's drop dropped its engine"
            );
            let handle = entity_of(z_subscriber_loan(&owned).cast()).expect("the block holds it");
            assert!(handle.engine().is_none(), "the handle reaches no engine");
            assert!(
                z_subscriber_keyexpr(z_subscriber_loan(&owned)).is_null(),
                "and lends no key"
            );
            assert_eq!(
                z_undeclare_subscriber(z_subscriber_move(&mut owned)),
                crate::result::Z_ERR_SESSION_CLOSED
            );
            assert!(
                entity_of(z_subscriber_loan(&owned).cast()).is_none(),
                "the block is null"
            );
        }
    }

    /// A declaration its door refuses leaves the caller's block null, whatever it held: the door
    /// nulls it first and writes a handle only for an entity declared. Turned red by a handle
    /// written for a refusal, or a block left as it was. The refusal is of a key longer than a row of
    /// the session stores, which every build makes.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_refused_declaration_leaves_the_block_null() {
        use crate::session::{listening_on_loopback, z_session_drop, z_session_move};

        let mut session = listening_on_loopback();
        let long = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES + 1);
        // SAFETY: any bits are a block the door overwrites.
        let mut owned: crate::pubsub::z_owned_subscriber_t =
            unsafe { core::mem::transmute([0xAAusize; 4]) };
        assert_ne!(
            declare_subscriber(&session, &mut owned, &long),
            crate::result::Z_OK,
            "CONTROL: a key no row stores is refused"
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
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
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
