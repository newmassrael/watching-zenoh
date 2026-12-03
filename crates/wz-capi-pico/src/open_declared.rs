// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_open_declared` and `zext_close_declared`: a session opened with its declarations as one
//! step, and closed with them.
//!
//! Doors wz has and zenoh-pico does not, declared in `zext.h`. A program that opens a session and
//! then declares its entities lets each link come up between the two, so a peer is told the
//! entities one by one after the link's first replay. Here the session is made with its links held
//! back, every entity declared into it, and then the links opened (`crate::session::open_before_links`):
//! each link's first replay carries the whole set. Each entity is declared through its kind's own
//! door, so what that door refuses is refused here, by its code.
//!
//! The tokio engine opens no session held back and answers `ZEXT_ERR_UNSUPPORTED`
//! (`docs/c-abi-engine-and-memory.md`, P5: its path of the C library goes).

use core::ffi::c_void;

use crate::abi::{z_loaned_keyexpr_t, z_moved_config_t};
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};
#[cfg(not(feature = "engine-tokio"))]
use crate::session::{open_before_links, requested, BeforeLinks};
use crate::session::{
    z_close, z_internal_session_null, z_loaned_session_t, z_open_options_t, z_owned_session_t,
};

/// A subscriber: `callback` is a `z_moved_closure_sample_t *`, `options` a
/// `z_subscriber_options_t *`, `entity` a `z_owned_subscriber_t *`.
pub const ZEXT_DECLARE_SUBSCRIBER: u8 = 0;
/// A queryable: `callback` is a `z_moved_closure_query_t *`, `options` a
/// `z_queryable_options_t *`, `entity` a `z_owned_queryable_t *`.
pub const ZEXT_DECLARE_QUERYABLE: u8 = 1;
/// A publisher: no `callback`, `options` a `z_publisher_options_t *`, `entity` a
/// `z_owned_publisher_t *`.
pub const ZEXT_DECLARE_PUBLISHER: u8 = 2;
/// A liveliness token: no `callback`, `options` a `z_liveliness_token_options_t *`, `entity` a
/// `z_owned_liveliness_token_t *`.
pub const ZEXT_DECLARE_TOKEN: u8 = 3;

/// One entity of a session opened with its declarations (`zext_open_declared`). Sized by the
/// program (`crate::sized`): every element of an array states the one size the program's struct
/// has, and a later build appends its fields at the end. 48 bytes on a 64-bit target, 24 on a
/// 32-bit one.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct zext_declaration_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// `ZEXT_DECLARE_*`.
    pub kind: u8,
    /// The key the entity is declared on.
    pub keyexpr: *const z_loaned_keyexpr_t,
    /// The kind's moved closure; NULL for a publisher and a token.
    pub callback: *mut c_void,
    /// The kind's options; NULL for its defaults.
    pub options: *mut c_void,
    /// The kind's owned handle, written when the open succeeds and left null otherwise.
    pub entity: *mut c_void,
}

/// The kinds of entity, as an element names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Subscriber,
    #[cfg(feature = "queryable")]
    Queryable,
    Publisher,
    #[cfg(feature = "liveliness")]
    Token,
}

impl Kind {
    /// The kind `code` names: `Z_EINVAL` for no kind, `ZEXT_ERR_UNSUPPORTED` for one this
    /// build does not declare.
    fn of(code: u8) -> Result<Self, ZResult> {
        match code {
            ZEXT_DECLARE_SUBSCRIBER => Ok(Self::Subscriber),
            #[cfg(feature = "queryable")]
            ZEXT_DECLARE_QUERYABLE => Ok(Self::Queryable),
            #[cfg(not(feature = "queryable"))]
            ZEXT_DECLARE_QUERYABLE => Err(crate::result::ZEXT_ERR_UNSUPPORTED),
            ZEXT_DECLARE_PUBLISHER => Ok(Self::Publisher),
            #[cfg(feature = "liveliness")]
            ZEXT_DECLARE_TOKEN => Ok(Self::Token),
            #[cfg(not(feature = "liveliness"))]
            ZEXT_DECLARE_TOKEN => Err(crate::result::ZEXT_ERR_UNSUPPORTED),
            _ => Err(Z_EINVAL),
        }
    }

    /// Whether the kind is declared with a closure the program moves in.
    fn takes_closure(self) -> bool {
        match self {
            Self::Subscriber => true,
            #[cfg(feature = "queryable")]
            Self::Queryable => true,
            Self::Publisher => false,
            #[cfg(feature = "liveliness")]
            Self::Token => false,
        }
    }
}

/// The elements of the program's array, read at the stride its first element states: `Z_ERR_NULL`
/// for a null array of a count, `Z_EINVAL` for a `struct_size` short of the struct, not a stride
/// of it, or not the same in every element. Nothing of an array refused here is taken.
///
/// # Safety
/// `declarations` is null or an array of `count` elements of the size its first states.
unsafe fn elements(
    declarations: *mut zext_declaration_t,
    count: usize,
) -> Result<Elements, ZResult> {
    if count == 0 {
        return Ok(Elements {
            base: core::ptr::null_mut(),
            stride: 0,
            count: 0,
        });
    }
    if declarations.is_null() {
        return Err(Z_ERR_NULL);
    }
    let stride = (*declarations).struct_size;
    let base_size = core::mem::size_of::<zext_declaration_t>();
    if stride < base_size
        || stride.checked_rem(core::mem::align_of::<zext_declaration_t>()) != Some(0)
    {
        return Err(Z_EINVAL);
    }
    let elements = Elements {
        base: declarations.cast::<u8>(),
        stride,
        count,
    };
    for at in 0..count {
        if (*elements.at(at)).struct_size != stride {
            return Err(Z_EINVAL);
        }
    }
    Ok(elements)
}

/// The program's array of declarations, as [`elements`] read it.
struct Elements {
    base: *mut u8,
    stride: usize,
    count: usize,
}

impl Elements {
    /// The element at `at`, below the count.
    fn at(&self, at: usize) -> *mut zext_declaration_t {
        self.base.wrapping_add(at.wrapping_mul(self.stride)).cast()
    }

    /// What every element states, judged before anything is taken: its kind known and built, its
    /// key and its handle given, and a closure given exactly where its kind takes one.
    ///
    /// # Safety
    /// The array is the program's, as [`elements`] read it.
    unsafe fn judged(&self) -> Result<(), ZResult> {
        for at in 0..self.count {
            let element = *self.at(at);
            let kind = Kind::of(element.kind)?;
            if element.keyexpr.is_null() || element.entity.is_null() {
                return Err(Z_ERR_NULL);
            }
            match (kind.takes_closure(), element.callback.is_null()) {
                (true, true) => return Err(Z_ERR_NULL),
                (false, false) => return Err(Z_EINVAL),
                _ => {}
            }
        }
        Ok(())
    }

    /// Null the handle and drop the closure of each element from `from` on, none of which was
    /// handed to its door: what an open that fails leaves of them.
    ///
    /// # Safety
    /// The array is the program's and was judged ([`Self::judged`]); no element from `from` on
    /// was handed to its door.
    unsafe fn forgo(&self, from: usize) {
        for at in from..self.count {
            let element = *self.at(at);
            let Ok(kind) = Kind::of(element.kind) else {
                continue;
            };
            null_entity(kind, element.entity);
            if !element.callback.is_null() {
                drop_closure(kind, element.callback);
            }
        }
    }
}

/// Null the owned handle `entity` of `kind`.
///
/// # Safety
/// `entity` is a writable owned handle of `kind`.
unsafe fn null_entity(kind: Kind, entity: *mut c_void) {
    match kind {
        Kind::Subscriber => crate::pubsub::z_internal_subscriber_null(entity.cast()),
        #[cfg(feature = "queryable")]
        Kind::Queryable => crate::query::z_internal_queryable_null(entity.cast()),
        Kind::Publisher => crate::pubsub::z_internal_publisher_null(entity.cast()),
        #[cfg(feature = "liveliness")]
        Kind::Token => crate::liveliness::z_internal_liveliness_token_null(entity.cast()),
    }
}

/// Drop the moved closure `callback` of `kind`, which runs the program's drop of its context.
///
/// # Safety
/// `callback` is a moved closure of `kind`, not handed to any door.
unsafe fn drop_closure(kind: Kind, callback: *mut c_void) {
    match kind {
        Kind::Subscriber => crate::pubsub::z_closure_sample_drop(callback.cast()),
        #[cfg(feature = "queryable")]
        Kind::Queryable => crate::query::z_closure_query_drop(callback.cast()),
        // Judged to carry none.
        Kind::Publisher => {}
        #[cfg(feature = "liveliness")]
        Kind::Token => {}
    }
}

/// Declare the entity `element` states into `session` through its kind's door, which writes its
/// handle and consumes its closure whatever it answers.
///
/// # Safety
/// `session` is a live loan; `element` was judged ([`Elements::judged`]).
#[cfg(not(feature = "engine-tokio"))]
unsafe fn declare_one(session: *const z_loaned_session_t, element: zext_declaration_t) -> ZResult {
    let Ok(kind) = Kind::of(element.kind) else {
        return Z_EINVAL;
    };
    match kind {
        Kind::Subscriber => crate::pubsub::z_declare_subscriber(
            session,
            element.entity.cast(),
            element.keyexpr,
            element.callback.cast(),
            element.options.cast_const().cast(),
        ),
        #[cfg(feature = "queryable")]
        Kind::Queryable => crate::query::z_declare_queryable(
            session,
            element.entity.cast(),
            element.keyexpr,
            element.callback.cast(),
            element.options.cast_const().cast(),
        ),
        Kind::Publisher => crate::pubsub::z_declare_publisher(
            session,
            element.entity.cast(),
            element.keyexpr,
            element.options.cast_const().cast(),
        ),
        #[cfg(feature = "liveliness")]
        Kind::Token => crate::liveliness::z_liveliness_declare_token(
            session,
            element.entity.cast(),
            element.keyexpr,
            element.options.cast_const().cast(),
        ),
    }
}

/// Undeclare the entity whose owned handle `entity` of `kind` holds, through its kind's door,
/// which leaves the handle null: what that door answers.
///
/// # Safety
/// `entity` is an owned handle of `kind`, null or live.
unsafe fn undeclare_one(kind: Kind, entity: *mut c_void) -> ZResult {
    match kind {
        Kind::Subscriber => {
            crate::pubsub::z_undeclare_subscriber(crate::pubsub::z_subscriber_move(entity.cast()))
        }
        #[cfg(feature = "queryable")]
        Kind::Queryable => {
            crate::query::z_undeclare_queryable(crate::query::z_queryable_move(entity.cast()))
        }
        Kind::Publisher => {
            crate::pubsub::z_undeclare_publisher(crate::pubsub::z_publisher_move(entity.cast()))
        }
        #[cfg(feature = "liveliness")]
        Kind::Token => crate::liveliness::z_liveliness_undeclare_token(
            crate::liveliness::z_liveliness_token_move(entity.cast()),
        ),
    }
}

/// The declarations an open makes into its session before the links open
/// ([`crate::session::BeforeLinks`]): how many were handed to their doors, so a failure undoes
/// those and forgoes the rest.
#[cfg(not(feature = "engine-tokio"))]
struct Declaring<'a> {
    elements: &'a Elements,
    /// The elements handed to their doors, from the first: each consumed its closure.
    handed: usize,
    /// Of those, the elements their doors declared, from the first.
    declared: usize,
}

#[cfg(not(feature = "engine-tokio"))]
impl BeforeLinks for Declaring<'_> {
    unsafe fn declare(&mut self, session: *const z_loaned_session_t) -> ZResult {
        for at in 0..self.elements.count {
            let element = *self.elements.at(at);
            // The door consumes the closure whatever it answers.
            self.handed = self.handed.saturating_add(1);
            let code = declare_one(session, element);
            if code != Z_OK {
                self.undo();
                return code;
            }
            self.declared = self.declared.saturating_add(1);
        }
        Z_OK
    }

    unsafe fn undo(&mut self) {
        for at in (0..self.declared).rev() {
            let element = *self.elements.at(at);
            if let Ok(kind) = Kind::of(element.kind) {
                let _ = undeclare_one(kind, element.entity);
            }
        }
        self.declared = 0;
    }
}

/// Open a session from `config` and `options` as `z_open` does, with every entity of the
/// `count` elements of `declarations` declared into it before any of its links is opened, so each
/// link's first replay carries the whole set; each element's handle is written when the open
/// succeeds.
///
/// A step that fails undoes every step before it, in reverse, and the session is not opened: every
/// handle is left null, every closure dropped and the config consumed, and the door answers the
/// failed step's code (`z_open`'s, or the kind's declare door's). Before anything is taken:
/// `Z_ERR_NULL` for a null session, array (with a count), key, handle, or closure of a subscriber or
/// queryable; `Z_EINVAL` for a `struct_size` short of the struct or not the same in every
/// element, a kind no `ZEXT_DECLARE_*` names, or a closure handed to a publisher or a token; an
/// array refused for its sizes or a null array is left as it was, the config consumed.
/// `ZEXT_ERR_UNSUPPORTED` for a kind this build does not declare, and on the tokio engine.
///
/// # Safety
/// As `z_open`'s for `session`, `config` and `options`; `declarations` is null or an array of
/// `count` elements of the size its first states, each as its kind's declare door reads it.
#[no_mangle]
pub unsafe extern "C" fn zext_open_declared(
    session: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    options: *const z_open_options_t,
    declarations: *mut zext_declaration_t,
    count: usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        // The out-param is null on every path that does not open, as `z_open`'s.
        if !session.is_null() {
            z_internal_session_null(session);
        }
        let elements = match elements(declarations, count) {
            Ok(elements) => elements,
            Err(code) => {
                consume_config(config);
                return code;
            }
        };
        if let Err(code) = elements.judged() {
            elements.forgo(0);
            consume_config(config);
            return code;
        }
        if session.is_null() {
            elements.forgo(0);
            consume_config(config);
            return Z_ERR_NULL;
        }
        open_judged(session, config, options, &elements)
    })
}

/// The open of [`zext_open_declared`] once its array is judged and its session given: the
/// session made with its links held back, the elements declared into it, then its links opened.
/// A failure forgoes every element not handed to its door.
///
/// # Safety
/// As [`zext_open_declared`]'s; `elements` was judged and `session` is not null.
#[cfg(not(feature = "engine-tokio"))]
unsafe fn open_judged(
    session: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    options: *const z_open_options_t,
    elements: &Elements,
) -> ZResult {
    let request = match requested(session, config, options) {
        Ok(request) => request,
        Err(code) => {
            elements.forgo(0);
            return code;
        }
    };
    let mut declaring = Declaring {
        elements,
        handed: 0,
        declared: 0,
    };
    let code = open_before_links(session, request, &mut declaring);
    if code != Z_OK {
        elements.forgo(declaring.handed);
    }
    code
}

/// The tokio engine opens no session held back (`docs/c-abi-engine-and-memory.md`, P5: its path
/// of the C library goes): every element forgone, the config consumed, and the door unsupported.
///
/// # Safety
/// As [`zext_open_declared`]'s; `elements` was judged.
#[cfg(feature = "engine-tokio")]
unsafe fn open_judged(
    _session: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    _options: *const z_open_options_t,
    elements: &Elements,
) -> ZResult {
    elements.forgo(0);
    consume_config(config);
    crate::result::ZEXT_ERR_UNSUPPORTED
}

/// Consume the config the program moved to a door that opens nothing, as `z_open` consumes one it
/// refuses.
///
/// # Safety
/// `config` is null or a valid moved config.
unsafe fn consume_config(config: *mut z_moved_config_t) {
    if !config.is_null() {
        crate::config::z_config_drop(config);
    }
}

/// Undeclare the entities of the `count` elements of `declarations`, the last first, each
/// through its kind's undeclare door, which leaves its handle null, then close `session` as
/// `z_close` does. Every step is made; the code is the first step's that did not answer `Z_OK`.
/// `Z_ERR_NULL` for a null session, or a null array of a count; `Z_EINVAL` for an array whose
/// sizes `zext_open_declared` refuses, nothing undeclared then. An element whose handle is null
/// is passed over.
///
/// # Safety
/// `session` is null or a live loan; `declarations` is null or an array of `count` elements of
/// the size its first states, each handle null or one of the kind the element names.
#[no_mangle]
pub unsafe extern "C" fn zext_close_declared(
    session: *mut z_loaned_session_t,
    declarations: *mut zext_declaration_t,
    count: usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        if session.is_null() {
            return Z_ERR_NULL;
        }
        let elements = match elements(declarations, count) {
            Ok(elements) => elements,
            Err(code) => return code,
        };
        let mut first = Z_OK;
        for at in (0..elements.count).rev() {
            let element = *elements.at(at);
            let Ok(kind) = Kind::of(element.kind) else {
                continue;
            };
            if element.entity.is_null() {
                continue;
            }
            let code = undeclare_one(kind, element.entity);
            if first == Z_OK {
                first = code;
            }
        }
        let closed = z_close(session, core::ptr::null());
        if first == Z_OK {
            first = closed;
        }
        first
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use crate::abi::z_owned_config_t;
    use crate::pubsub::{
        z_closure_sample, z_closure_sample_move, z_internal_publisher_check,
        z_internal_subscriber_check, z_owned_closure_sample_t, z_owned_publisher_t,
        z_owned_subscriber_t,
    };

    unsafe extern "C" fn count_drop(context: *mut c_void) {
        (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
    }

    /// A sample closure that calls nothing and counts its drops in `drops`.
    fn counted_closure(drops: &AtomicUsize) -> z_owned_closure_sample_t {
        // SAFETY: `closure` is a live value of this frame; the context outlives every drop the
        // caller lets happen.
        unsafe {
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(
                    &mut closure,
                    None,
                    Some(count_drop),
                    core::ptr::from_ref(drops).cast_mut().cast(),
                ),
                Z_OK
            );
            closure
        }
    }

    /// An element of `kind` on `key` of the size this build's struct has.
    fn element(
        kind: u8,
        key: &z_loaned_keyexpr_t,
        callback: *mut c_void,
        entity: *mut c_void,
    ) -> zext_declaration_t {
        zext_declaration_t {
            struct_size: core::mem::size_of::<zext_declaration_t>(),
            kind,
            keyexpr: key,
            callback,
            options: core::ptr::null_mut(),
            entity,
        }
    }

    /// The struct a program compiles is the one the library reads: its size on each width.
    /// Turned red by a field added or moved anywhere but at the end.
    #[test]
    fn a_declaration_has_the_size_the_header_states() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(core::mem::size_of::<zext_declaration_t>(), 48);
        #[cfg(target_pointer_width = "32")]
        assert_eq!(core::mem::size_of::<zext_declaration_t>(), 24);
        assert_eq!(
            core::mem::offset_of!(zext_declaration_t, keyexpr),
            core::mem::size_of::<usize>() * 2
        );
    }

    /// The kinds an element names: each `ZEXT_DECLARE_*` the build declares, `Z_EINVAL` for a
    /// code none names, and `ZEXT_ERR_UNSUPPORTED` for a kind the build leaves out. Turned red by
    /// an unknown code read as a kind, or an unbuilt kind refused as unknown.
    #[test]
    fn a_kind_is_named_by_its_code_and_one_the_build_leaves_out_is_unsupported() {
        assert_eq!(Kind::of(ZEXT_DECLARE_SUBSCRIBER), Ok(Kind::Subscriber));
        assert_eq!(Kind::of(ZEXT_DECLARE_PUBLISHER), Ok(Kind::Publisher));
        assert_eq!(Kind::of(4), Err(Z_EINVAL));
        assert_eq!(Kind::of(u8::MAX), Err(Z_EINVAL));
        #[cfg(feature = "queryable")]
        assert_eq!(Kind::of(ZEXT_DECLARE_QUERYABLE), Ok(Kind::Queryable));
        #[cfg(not(feature = "queryable"))]
        assert_eq!(
            Kind::of(ZEXT_DECLARE_QUERYABLE),
            Err(crate::result::ZEXT_ERR_UNSUPPORTED)
        );
        #[cfg(feature = "liveliness")]
        assert_eq!(Kind::of(ZEXT_DECLARE_TOKEN), Ok(Kind::Token));
        #[cfg(not(feature = "liveliness"))]
        assert_eq!(
            Kind::of(ZEXT_DECLARE_TOKEN),
            Err(crate::result::ZEXT_ERR_UNSUPPORTED)
        );
    }

    /// The array is read at the stride its first element states: an empty array of no pointer is
    /// none, a null array of a count is `Z_ERR_NULL`, a size short of the struct, not a stride of
    /// it, or not the same in every element is `Z_EINVAL`, and a larger struct a later program
    /// was compiled with is read at its own stride. Turned red by an element read at the library's
    /// size instead of the program's, or a size that differs between elements taken.
    #[test]
    fn the_array_is_read_at_the_stride_its_elements_state() {
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct Wider {
            base: zext_declaration_t,
            later: u64,
        }
        let key = z_loaned_keyexpr_t::borrowed("demo/od".as_ptr(), "demo/od".len());
        let base = element(
            ZEXT_DECLARE_PUBLISHER,
            &key,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        );
        // SAFETY: every array is a live value of this frame, of the count handed.
        unsafe {
            let none = elements(core::ptr::null_mut(), 0).expect("an empty array");
            assert_eq!(none.count, 0);
            assert_eq!(elements(core::ptr::null_mut(), 1).err(), Some(Z_ERR_NULL));

            let mut short = [base];
            short[0].struct_size = core::mem::size_of::<usize>();
            assert_eq!(elements(short.as_mut_ptr(), 1).err(), Some(Z_EINVAL));

            let mut odd = [Wider { base, later: 0 }; 2];
            odd[0].base.struct_size = core::mem::size_of::<zext_declaration_t>() + 1;
            odd[1].base.struct_size = odd[0].base.struct_size;
            assert_eq!(elements(odd.as_mut_ptr().cast(), 1).err(), Some(Z_EINVAL));

            let mut mixed = [Wider { base, later: 0 }; 2];
            mixed[0].base.struct_size = core::mem::size_of::<Wider>();
            assert_eq!(
                elements(mixed.as_mut_ptr().cast(), 2).err(),
                Some(Z_EINVAL),
                "the second states the library's size, the first a wider one"
            );

            let mut wider = [Wider { base, later: 7 }; 2];
            for one in &mut wider {
                one.base.struct_size = core::mem::size_of::<Wider>();
            }
            wider[1].base.kind = ZEXT_DECLARE_SUBSCRIBER;
            let read = elements(wider.as_mut_ptr().cast(), 2).expect("a wider struct");
            assert_eq!(read.stride, core::mem::size_of::<Wider>());
            assert_eq!(
                (*read.at(1)).kind,
                ZEXT_DECLARE_SUBSCRIBER,
                "the second element, at the program's stride"
            );
            assert_eq!(
                wider[0].later, 7,
                "the program's bytes past the struct are its own"
            );
        }
    }

    /// What an element states is judged before anything is taken: a null key or handle and a
    /// subscriber without a closure are `Z_ERR_NULL`, a publisher handed a closure is
    /// `Z_EINVAL`, and every element of a refused array has its handle nulled and its closure
    /// dropped once, the config consumed and the session left null. Turned red by an array
    /// declared in part before its refusal, or a closure the refusal leaves undropped.
    #[test]
    fn an_array_refused_by_what_it_states_takes_nothing_and_drops_every_closure() {
        let key = z_loaned_keyexpr_t::borrowed("demo/od".as_ptr(), "demo/od".len());
        let drops = AtomicUsize::new(0);
        // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
        unsafe {
            for (refused_kind, refused_key, expected) in [
                (ZEXT_DECLARE_SUBSCRIBER, core::ptr::null(), Z_ERR_NULL),
                (4u8, &key as *const z_loaned_keyexpr_t, Z_EINVAL),
            ] {
                drops.store(0, Ordering::SeqCst);
                let mut first_closure = counted_closure(&drops);
                let mut second_closure = counted_closure(&drops);
                let mut first: z_owned_subscriber_t = core::mem::zeroed();
                let mut second: z_owned_subscriber_t = core::mem::zeroed();
                let mut declarations = [
                    element(
                        ZEXT_DECLARE_SUBSCRIBER,
                        &key,
                        z_closure_sample_move(&mut first_closure).cast(),
                        core::ptr::from_mut(&mut first).cast(),
                    ),
                    element(
                        refused_kind,
                        &key,
                        z_closure_sample_move(&mut second_closure).cast(),
                        core::ptr::from_mut(&mut second).cast(),
                    ),
                ];
                declarations[1].keyexpr = refused_key;
                let mut config: z_owned_config_t = core::mem::zeroed();
                assert_eq!(crate::config::z_config_default(&mut config), Z_OK);
                let mut session: z_owned_session_t = core::mem::zeroed();
                assert_eq!(
                    zext_open_declared(
                        &mut session,
                        crate::config::z_config_move(&mut config),
                        core::ptr::null(),
                        declarations.as_mut_ptr(),
                        declarations.len(),
                    ),
                    expected
                );
                assert!(
                    !crate::config::z_internal_config_check(&config),
                    "the config consumed"
                );
                assert!(!crate::session::z_internal_session_check(&session));
                assert!(!z_internal_subscriber_check(&first));
                let dropped = drops.load(Ordering::SeqCst);
                if refused_kind == ZEXT_DECLARE_SUBSCRIBER {
                    assert_eq!(dropped, 2, "both subscribers' closures, once each");
                } else {
                    // An element of no kind holds a closure of no type the library knows.
                    assert_eq!(dropped, 1, "the subscriber's closure, once");
                    crate::pubsub::z_closure_sample_drop(z_closure_sample_move(
                        &mut second_closure,
                    ));
                }
            }

            let mut closure = counted_closure(&drops);
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            let mut declarations = [element(
                ZEXT_DECLARE_PUBLISHER,
                &key,
                z_closure_sample_move(&mut closure).cast(),
                core::ptr::from_mut(&mut publisher).cast(),
            )];
            let mut session: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                zext_open_declared(
                    &mut session,
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    declarations.as_mut_ptr(),
                    1,
                ),
                Z_EINVAL,
                "a closure handed to a publisher"
            );
            assert!(!z_internal_publisher_check(&publisher));
            crate::pubsub::z_closure_sample_drop(z_closure_sample_move(&mut closure));
        }
    }

    /// An array refused for its sizes, or a null session, is answered before anything is taken
    /// beyond what the door says: sizes refused leave every closure to the program, a null
    /// session drops them, and a null array of a count is `Z_ERR_NULL`. Turned red by closures
    /// dropped through an array whose stride the library could not read.
    #[test]
    fn an_array_of_unreadable_sizes_is_left_to_the_program_and_a_null_session_drops_it() {
        let key = z_loaned_keyexpr_t::borrowed("demo/od".as_ptr(), "demo/od".len());
        let drops = AtomicUsize::new(0);
        // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
        unsafe {
            let mut closure = counted_closure(&drops);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let mut declarations = [element(
                ZEXT_DECLARE_SUBSCRIBER,
                &key,
                z_closure_sample_move(&mut closure).cast(),
                core::ptr::from_mut(&mut subscriber).cast(),
            )];
            declarations[0].struct_size = 1;
            let mut session: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                zext_open_declared(
                    &mut session,
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    declarations.as_mut_ptr(),
                    1,
                ),
                Z_EINVAL
            );
            assert_eq!(drops.load(Ordering::SeqCst), 0, "left to the program");
            assert_eq!(
                zext_open_declared(
                    &mut session,
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    1,
                ),
                Z_ERR_NULL
            );

            declarations[0].struct_size = core::mem::size_of::<zext_declaration_t>();
            assert_eq!(
                zext_open_declared(
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    core::ptr::null(),
                    declarations.as_mut_ptr(),
                    1,
                ),
                Z_ERR_NULL
            );
            assert_eq!(
                drops.load(Ordering::SeqCst),
                1,
                "dropped once by the refusal"
            );
            assert!(!z_internal_subscriber_check(&subscriber));
            assert_eq!(
                zext_close_declared(core::ptr::null_mut(), declarations.as_mut_ptr(), 1),
                Z_ERR_NULL
            );
        }
    }

    /// The tokio engine opens no session held back: the door answers `ZEXT_ERR_UNSUPPORTED`,
    /// every closure dropped once and the config consumed. Turned red by a tokio open that
    /// declares after its links came up, or one that keeps a closure.
    #[cfg(feature = "engine-tokio")]
    #[test]
    fn the_tokio_engine_refuses_a_session_held_back() {
        let key = z_loaned_keyexpr_t::borrowed("demo/od".as_ptr(), "demo/od".len());
        let drops = AtomicUsize::new(0);
        // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
        unsafe {
            let mut closure = counted_closure(&drops);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let mut declarations = [element(
                ZEXT_DECLARE_SUBSCRIBER,
                &key,
                z_closure_sample_move(&mut closure).cast(),
                core::ptr::from_mut(&mut subscriber).cast(),
            )];
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(crate::config::z_config_default(&mut config), Z_OK);
            let mut session: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                zext_open_declared(
                    &mut session,
                    crate::config::z_config_move(&mut config),
                    core::ptr::null(),
                    declarations.as_mut_ptr(),
                    1,
                ),
                crate::result::ZEXT_ERR_UNSUPPORTED
            );
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            assert!(!crate::config::z_internal_config_check(&config));
            assert!(!z_internal_subscriber_check(&subscriber));
        }
    }
}

/// The opens of the cooperative engine: a session listening on the loopback, opened with its
/// declarations and closed with them, and one whose links are refused after them.
#[cfg(all(test, not(feature = "engine-tokio"), feature = "peer"))]
mod open_tests {
    use super::*;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use crate::abi::z_owned_config_t;
    use crate::config::{z_config_default, z_config_loan_mut, z_config_move, zp_config_insert};
    use crate::pubsub::{
        z_closure_sample, z_closure_sample_move, z_internal_publisher_check,
        z_internal_subscriber_check, z_owned_closure_sample_t, z_owned_publisher_t,
        z_owned_subscriber_t,
    };
    use crate::session::{
        z_internal_session_check, z_open, z_session_drop, z_session_loan_mut, z_session_move,
    };

    unsafe extern "C" fn count_drop(context: *mut c_void) {
        (*(context as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
    }

    /// A config that listens on `locator`.
    fn listening(locator: &core::ffi::CStr) -> z_owned_config_t {
        // SAFETY: `config` is a live value of this frame.
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zp_config_insert(
                    z_config_loan_mut(&mut config),
                    crate::config::Z_CONFIG_LISTEN_KEY,
                    locator.as_ptr()
                ),
                Z_OK
            );
            config
        }
    }

    /// A subscriber and a publisher are declared into a session before its listener is bound,
    /// the open answers `Z_OK` with both handles written, and the close undeclares both, leaves
    /// their handles null, drops the subscriber's closure once and closes the session. Turned red
    /// by an open that writes no handle, or a close that leaves an entity standing.
    #[test]
    fn a_session_opens_and_closes_with_its_declarations() {
        let key = z_loaned_keyexpr_t::borrowed("demo/od/open".as_ptr(), "demo/od/open".len());
        let drops = AtomicUsize::new(0);
        // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
        unsafe {
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(
                    &mut closure,
                    None,
                    Some(count_drop),
                    core::ptr::from_ref(&drops).cast_mut().cast(),
                ),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            let size = core::mem::size_of::<zext_declaration_t>();
            let mut declarations = [
                zext_declaration_t {
                    struct_size: size,
                    kind: ZEXT_DECLARE_SUBSCRIBER,
                    keyexpr: &key,
                    callback: z_closure_sample_move(&mut closure).cast(),
                    options: core::ptr::null_mut(),
                    entity: core::ptr::from_mut(&mut subscriber).cast(),
                },
                zext_declaration_t {
                    struct_size: size,
                    kind: ZEXT_DECLARE_PUBLISHER,
                    keyexpr: &key,
                    callback: core::ptr::null_mut(),
                    options: core::ptr::null_mut(),
                    entity: core::ptr::from_mut(&mut publisher).cast(),
                },
            ];
            let mut config = listening(c"tcp/127.0.0.1:0");
            let mut session: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                zext_open_declared(
                    &mut session,
                    z_config_move(&mut config),
                    core::ptr::null(),
                    declarations.as_mut_ptr(),
                    declarations.len(),
                ),
                Z_OK
            );
            assert!(z_internal_session_check(&session));
            assert!(
                z_internal_subscriber_check(&subscriber),
                "the subscriber's handle"
            );
            assert!(
                z_internal_publisher_check(&publisher),
                "the publisher's handle"
            );
            assert_eq!(
                drops.load(Ordering::SeqCst),
                0,
                "CONTROL: the closure is held"
            );

            assert_eq!(
                zext_close_declared(
                    z_session_loan_mut(&mut session),
                    declarations.as_mut_ptr(),
                    declarations.len(),
                ),
                Z_OK
            );
            assert!(!z_internal_subscriber_check(&subscriber));
            assert!(!z_internal_publisher_check(&publisher));
            assert_eq!(drops.load(Ordering::SeqCst), 1, "the closure, once");
            z_session_drop(z_session_move(&mut session));
        }
    }

    /// A listener whose port another socket holds is refused once the declarations are in: the
    /// open answers what `z_open` answers for the same config, the declarations are undone,
    /// their handles left null and their closures dropped once, and no session is written. The
    /// CONTROL is `z_open` of the same config. Turned red by a refusal of the links that leaves
    /// a declaration standing or a closure undropped.
    #[test]
    fn links_refused_after_the_declarations_undo_them() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("a port of the loopback");
        let port = taken.local_addr().expect("its address").port();
        let locator = alloc::ffi::CString::new(alloc::format!("tcp/127.0.0.1:{port}"))
            .expect("no NUL in a locator");
        let key = z_loaned_keyexpr_t::borrowed("demo/od/refused".as_ptr(), "demo/od/refused".len());
        let drops = AtomicUsize::new(0);
        // SAFETY: every pointer is to a live value of this frame, of the kind its element names.
        unsafe {
            let mut control_config = listening(&locator);
            let mut control: z_owned_session_t = core::mem::zeroed();
            let refused = z_open(
                &mut control,
                z_config_move(&mut control_config),
                core::ptr::null(),
            );
            assert_ne!(refused, Z_OK, "CONTROL: the port is held");

            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(
                    &mut closure,
                    None,
                    Some(count_drop),
                    core::ptr::from_ref(&drops).cast_mut().cast(),
                ),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let mut declarations = [zext_declaration_t {
                struct_size: core::mem::size_of::<zext_declaration_t>(),
                kind: ZEXT_DECLARE_SUBSCRIBER,
                keyexpr: &key,
                callback: z_closure_sample_move(&mut closure).cast(),
                options: core::ptr::null_mut(),
                entity: core::ptr::from_mut(&mut subscriber).cast(),
            }];
            let mut config = listening(&locator);
            let mut session: z_owned_session_t = core::mem::zeroed();
            assert_eq!(
                zext_open_declared(
                    &mut session,
                    z_config_move(&mut config),
                    core::ptr::null(),
                    declarations.as_mut_ptr(),
                    1,
                ),
                refused
            );
            assert!(!z_internal_session_check(&session));
            assert!(!z_internal_subscriber_check(&subscriber));
            assert_eq!(drops.load(Ordering::SeqCst), 1, "the closure, once");
        }
        drop(taken);
    }
}
