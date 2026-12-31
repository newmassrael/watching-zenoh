// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors that limit an entity, a get or a put to a set of the session's links (policy
//! `entity-link-restriction`), wz's own and declared in `zext.h`.
//!
//! A set is a value of its own, [`zext_link_set_t`], made once and placed in the options of any
//! door that states one (rule N1 of `docs/design/zext-conventions.md`): each declaring door here is
//! its upstream call with one sized options struct more, whose `links` member is the set, and a
//! set of no slot, which zeroed options hold, states none, so the call is its upstream twin's. A get
//! and a put state theirs in the options of `zext_get` and `zext_put`, read here too
//! (`links_on`). The links are named by slots the engine numbers them by
//! (`wz_session_core::link_restriction`): the endpoint in connect row `r` first, then the port in
//! each row of the list the session listens on, then the group in each row of the list of groups
//! it joins, each range as wide as the build's limit on its rows.
//!
//! The order of the refusals, as the zenoh-c ABI's doors of the same capability answer them
//! (`wz_capi_c_*_ext`): options the size rule refuses (`crate::sized_in`), or whose reserved
//! bytes are set, whatever the session; then a session that is not there is `Z_ERR_NULL`; then
//! the set is admitted by the session's own policy, as its open resolved it, and with the policy
//! off the door answers `ZEXT_ERR_POLICY_OFF`. An engine that cannot carry a set out answers
//! `ZEXT_ERR_UNSUPPORTED`. Each refusal declares and sends nothing, and what the call moved in (a
//! closure, a payload, the options' moved values) is consumed on every path, as the upstream call
//! consumes it.
//!
//! A publisher's set is kept where the engine keeps what every write of it is sent by, its write
//! filter's record (`wz_capi_port::SessionApi::limit_write_filter_links`), not in its handle, which is pico's
//! block of four words, full on a 32-bit target: each put and delete of it that states no set of its
//! own goes by that set.

use wz_session_core::link_restriction::{LinkRestriction, LinkRestrictionError};

use crate::abi::z_loaned_keyexpr_t;
#[cfg(feature = "keyexpr-on-links")]
use crate::abi::z_owned_keyexpr_t;
use crate::door_links::DoorLinks;
use crate::liveliness::{
    z_liveliness_subscriber_options_t, z_liveliness_token_options_t, z_owned_liveliness_token_t,
};
use crate::pubsub::{z_moved_closure_sample_t, z_owned_subscriber_t};
use crate::querier::{z_owned_querier_t, z_querier_options_t};
use crate::query::{z_moved_closure_query_t, z_owned_queryable_t, z_queryable_options_t};
use crate::result::{
    ZResult, ZEXT_ERR_POLICY_OFF, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_OK,
};
use crate::session::{z_loaned_session_t, z_subscriber_options_t};
use crate::sized_in::{judge_size, read_judged, SizedIn};

pub use crate::link_slots::zext_link_set_t;
pub use crate::publication::zext_link_rule_t;

/// Write into `out` the set of the `count` slots `slots` names; a slot named twice is named
/// once. `Z_ERR_NULL` for a null `out`, or a null `slots` with a count, and `Z_EINVAL`
/// for no slot or a slot past 63; `out` is left as it was on either.
///
/// # Safety
/// `out` must be null or writable; `slots` null or readable for `count` bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_link_set_from_slots(
    out: *mut zext_link_set_t,
    slots: *const u8,
    count: usize,
) -> ZResult {
    crate::ffi::guarded(|| {
        if out.is_null() || (slots.is_null() && count != 0) {
            return Z_ERR_NULL;
        }
        let named: &[u8] = if count == 0 {
            &[]
        } else {
            // SAFETY: the caller's: `slots` is readable for `count` bytes, and not null here.
            unsafe { core::slice::from_raw_parts(slots, count) }
        };
        match LinkRestriction::only(named.iter().copied()) {
            Ok(LinkRestriction::Only(mask)) => {
                // SAFETY: the caller's: `out` is writable, and not null here.
                unsafe { out.write(zext_link_set_t { slots: mask }) };
                Z_OK
            }
            Ok(LinkRestriction::Any) | Err(_) => Z_EINVAL,
        }
    })
}

/// The set a value names, `Z_EINVAL` for one that names no slot.
pub(crate) fn restriction_of(links: &zext_link_set_t) -> Result<LinkRestriction, ZResult> {
    LinkRestriction::of_mask(links.slots).map_err(refusal)
}

/// The code a refused set answers.
fn refusal(refused: LinkRestrictionError) -> ZResult {
    match refused {
        LinkRestrictionError::PolicyOff => ZEXT_ERR_POLICY_OFF,
        LinkRestrictionError::Empty | LinkRestrictionError::SlotOutOfRange(_) => Z_EINVAL,
    }
}

/// The set `links`, the `links` member of a door's options, states, admitted on the session `zs`
/// names (see the module doc for the order), as the door hands it to the body it shares with its
/// upstream twin: none for a set of no slot, the member's default.
///
/// # Safety
/// `zs` must be null or a live loaned session.
// One body every door calls, so a door is this call and its body's, not a copy of the checks.
#[inline(never)]
pub(crate) unsafe fn links_on(zs: *const z_loaned_session_t, links: zext_link_set_t) -> DoorLinks {
    if links.slots == 0 {
        return DoorLinks::NONE;
    }
    DoorLinks::of(restriction_of(&links).and_then(|links| {
        // SAFETY: the caller's.
        match unsafe { crate::session::session_handle(zs) } {
            Some(handle) => links.admit_by(&handle.ext.policy).map_err(refusal),
            None => Err(Z_ERR_NULL),
        }
    }))
}

/// The head every declaring door's options share, laid out as the options with a rule are: the
/// set at one offset in each, the rule past it in those that have one. Every door's options are
/// read as this head ([`stated_in`]), no further than the door's own struct, so options without
/// a rule are read with none.
#[repr(C)]
struct StatedHead {
    struct_size: usize,
    reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    links: zext_link_set_t,
    link_rule: zext_link_rule_t,
    reserved_rule: [u8; 6],
}

/// The bytes of the head every program of a declaring door's options has, the size and the set: the
/// one base of them all, which `declare_options!` holds each to.
const STATED_BASE: usize = crate::struct_bases::zext_subscriber_options_t;

/// How a declaring door's options are read as the head ([`StatedHead`]).
#[derive(Clone, Copy)]
pub(crate) struct Shape {
    /// The bytes of this build's struct: the head whole for options with a rule, its base for
    /// options without one.
    own: usize,
    /// Whether the entity hears samples, which a rule that hears every link is stated for alone.
    hears: bool,
}

/// The options of a declaring door of this module, whose one member is the set of links the
/// entity or the key is declared on.
pub(crate) trait DeclareOptions: SizedIn + Default {
    /// How the options are read, made where their layout is checked against the head
    /// (`declare_options!`).
    const SHAPE: Shape;
    /// Options of this build's size stating `links`.
    #[cfg(test)]
    fn on(links: zext_link_set_t) -> Self;
}

/// The options `$options` read as the head, their layout checked against it at compile time:
/// `ruled` options are the head whole, `plain` ones its base, each with the head's base.
macro_rules! declare_options {
    ($options:ty, ruled, hears: $hears:expr) => {
        const _: () = {
            let rule = core::mem::offset_of!($options, link_rule);
            let reserved = core::mem::offset_of!($options, reserved_rule);
            assert!(
                core::mem::size_of::<$options>() == core::mem::size_of::<StatedHead>()
                    && rule == core::mem::offset_of!(StatedHead, link_rule)
                    && reserved == core::mem::offset_of!(StatedHead, reserved_rule)
            );
        };
        declare_options!(@shape $options, $hears);
    };
    ($options:ty, plain) => {
        const _: () = assert!(
            core::mem::size_of::<$options>() == core::mem::offset_of!(StatedHead, link_rule)
        );
        declare_options!(@shape $options, false);
    };
    (@shape $options:ty, $hears:expr) => {
        const _: () = {
            let links = core::mem::offset_of!($options, links);
            assert!(
                links == core::mem::offset_of!(StatedHead, links)
                    && <$options as SizedIn>::BASE == STATED_BASE
            );
        };
        impl DeclareOptions for $options {
            const SHAPE: Shape = Shape {
                own: core::mem::size_of::<$options>(),
                hears: $hears,
            };
            #[cfg(test)]
            fn on(links: zext_link_set_t) -> Self {
                Self {
                    links,
                    ..Self::default()
                }
            }
        }
    };
}

/// The defaults the `*_options_default` doors of options with a rule write: no set, no rule.
const RULED_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized zext_subscriber_options_t);

/// The defaults the `*_options_default` doors of options without a rule write: no set.
const STATED_DEFAULTS: crate::option_defaults::Defaults =
    crate::option_defaults::defaults!(sized zext_liveliness_subscriber_options_t);

/// What a declaring door's options at `ext`, read as `shape` says, state, admitted on the session
/// `zs` names: no set for null options or a set of no slot; the size rule's code for options it
/// refuses and `ZEXT_ERR_UNSUPPORTED` for a reserved byte set, each answered as a refused set is,
/// once what the call moved in is consumed.
///
/// # Safety
/// `zs` must be null or a live loaned session, and `ext` null or options of their `struct_size`
/// whose layout `shape` was made for ([`DeclareOptions::SHAPE`]).
// One body for every declaring door's options, which share the head: a door only calls it.
#[inline(never)]
unsafe fn stated_in(zs: *const z_loaned_session_t, ext: *const u8, shape: Shape) -> DoorLinks {
    if ext.is_null() {
        return DoorLinks::NONE;
    }
    // SAFETY: the caller's.
    let code = unsafe { judge_size(ext, shape.own, STATED_BASE) };
    if code != Z_OK {
        return DoorLinks::of(Err(code));
    }
    let mut head = core::mem::MaybeUninit::<StatedHead>::zeroed();
    // SAFETY: options judged neither null nor short, read into the head, which is no shorter than
    // `shape.own` (`declare_options!`).
    unsafe { read_judged(ext, head.as_mut_ptr().cast::<u8>(), shape.own, STATED_BASE) };
    // SAFETY: all-zero bytes are a head, and the bytes read over them are the program's options,
    // laid out as the head's first `shape.own` bytes.
    let head = unsafe { head.assume_init() };
    if head
        .reserved_size
        .iter()
        .chain(&head.reserved_rule)
        .any(|byte| *byte != 0)
    {
        return DoorLinks::of(Err(ZEXT_ERR_UNSUPPORTED));
    }
    // SAFETY: the caller's.
    unsafe { ruled_on(zs, head.links, head.link_rule, shape.hears) }
}

/// [`stated_in`] of options of type `T`, as the doors call it.
///
/// # Safety
/// As [`stated_in`].
#[cfg(test)]
unsafe fn stated_on<T: DeclareOptions>(zs: *const z_loaned_session_t, ext: *const T) -> DoorLinks {
    // SAFETY: the caller's; `T::SHAPE` is made for `T`.
    unsafe { stated_in(zs, ext.cast(), T::SHAPE) }
}

/// The set `links` read by the rule of `bits` (`ZEXT_LINK_RULE_*`), for an entity that hears
/// samples where `hears`, admitted on the session `zs` names: [`links_on`]'s answer for no rule;
/// `ZEXT_ERR_UNSUPPORTED` for a bit no rule names, and for any rule in a build without
/// `entity-link-rules`; `Z_EINVAL` for a rule its bits cannot be (the registered peers alone
/// without the two conditions it narrows, every link heard by an entity that hears nothing, an
/// entity on every link with another rule or a set beside it); then
/// the session and its policy as for a set, a rule admitted by `entity-link-restriction` as a set
/// is, whatever set it reads.
///
/// # Safety
/// `zs` must be null or a live loaned session.
// Out of line with `stated_on`: one body for every declaring door's options.
#[inline(never)]
pub(crate) unsafe fn ruled_on(
    zs: *const z_loaned_session_t,
    links: zext_link_set_t,
    bits: zext_link_rule_t,
    hears: bool,
) -> DoorLinks {
    if bits == 0 {
        // SAFETY: the caller's.
        return unsafe { links_on(zs, links) };
    }
    #[cfg(not(feature = "entity-link-rules"))]
    {
        let _ = hears;
        DoorLinks::of(Err(ZEXT_ERR_UNSUPPORTED))
    }
    #[cfg(feature = "entity-link-rules")]
    {
        use wz_session_core::link_restriction::{EntityLinks, LinkRule, LinkRuleError};
        let rule = match LinkRule::of_bits(bits, hears) {
            Ok(rule) => rule,
            Err(LinkRuleError::Unknown(_)) => return DoorLinks::of(Err(ZEXT_ERR_UNSUPPORTED)),
            Err(
                LinkRuleError::RegisteredOnlyAlone
                | LinkRuleError::HearAllNotSubscriber
                | LinkRuleError::EveryLinkNotAlone,
            ) => return DoorLinks::of(Err(Z_EINVAL)),
        };
        if rule.every_link() && links.slots != 0 {
            return DoorLinks::of(Err(Z_EINVAL));
        }
        // SAFETY: the caller's.
        let Some(handle) = (unsafe { crate::session::session_handle(zs) }) else {
            return DoorLinks::of(Err(Z_ERR_NULL));
        };
        if !handle.ext.policy.entity_link_restriction() {
            return DoorLinks::of(Err(ZEXT_ERR_POLICY_OFF));
        }
        // SAFETY: the caller's.
        let set = unsafe { links_on(zs, links) }.admitted();
        DoorLinks::ruled(set.map(|set| EntityLinks::ruled(set, rule)))
    }
}

/// The options of `zext_declare_subscriber` beside upstream's, read from a struct the program sized
/// (`crate::sized_in`): the set of links the subscriber is declared on, which it hears alone.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_subscriber_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The set of links; one of no slot states none.
    pub links: zext_link_set_t,
    /// How the set is read (`ZEXT_LINK_RULE_*`, `entity-link-rules`): zero for the reading with
    /// no rule, either name of a link admitting it, which a struct of a program built before the
    /// member reads.
    pub link_rule: zext_link_rule_t,
    /// Zero.
    pub reserved_rule: [u8; 6],
}

impl Default for zext_subscriber_options_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            links: zext_link_set_t { slots: 0 },
            link_rule: 0,
            reserved_rule: [0; 6],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its defaults: no set and no
// rule. `link_rule` was added past the struct as it was made, so a program built before it hands
// the base and is read with no rule.
crate::sized_in::sized_in!(unsafe zext_subscriber_options_t, reserved: [
    reserved_size,
    reserved_rule,
]);

declare_options!(zext_subscriber_options_t, ruled, hears: true);

/// Write the defaults of `zext_subscriber_options_t` (no set) no further than its `struct_size`.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_subscriber_options_default(options: *mut zext_subscriber_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), RULED_DEFAULTS) };
}

/// The options of `zext_declare_queryable` beside upstream's, read from a struct the program sized
/// (`crate::sized_in`): the set of links the queryable is declared on, which it answers alone.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_queryable_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The set of links; one of no slot states none.
    pub links: zext_link_set_t,
    /// How the set is read (`ZEXT_LINK_RULE_*`, `entity-link-rules`): zero for the reading with
    /// no rule, either name of a link admitting it, which a struct of a program built before the
    /// member reads.
    pub link_rule: zext_link_rule_t,
    /// Zero.
    pub reserved_rule: [u8; 6],
}

impl Default for zext_queryable_options_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            links: zext_link_set_t { slots: 0 },
            link_rule: 0,
            reserved_rule: [0; 6],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its defaults: no set and no
// rule. `link_rule` was added past the struct as it was made, so a program built before it hands
// the base and is read with no rule.
crate::sized_in::sized_in!(unsafe zext_queryable_options_t, reserved: [
    reserved_size,
    reserved_rule,
]);

declare_options!(zext_queryable_options_t, ruled, hears: false);

/// Write the defaults of `zext_queryable_options_t` (no set) no further than its `struct_size`.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_queryable_options_default(options: *mut zext_queryable_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), RULED_DEFAULTS) };
}

/// The options of `zext_declare_querier` beside upstream's, read from a struct the program sized
/// (`crate::sized_in`): the set of links every get of the querier is asked on.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_querier_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The set of links; one of no slot states none.
    pub links: zext_link_set_t,
    /// How the set is read (`ZEXT_LINK_RULE_*`, `entity-link-rules`): zero for the reading with
    /// no rule, either name of a link admitting it, which a struct of a program built before the
    /// member reads.
    pub link_rule: zext_link_rule_t,
    /// Zero.
    pub reserved_rule: [u8; 6],
}

impl Default for zext_querier_options_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            links: zext_link_set_t { slots: 0 },
            link_rule: 0,
            reserved_rule: [0; 6],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its defaults: no set and no
// rule. `link_rule` was added past the struct as it was made, so a program built before it hands
// the base and is read with no rule.
crate::sized_in::sized_in!(unsafe zext_querier_options_t, reserved: [reserved_size, reserved_rule]);

declare_options!(zext_querier_options_t, ruled, hears: false);

/// Write the defaults of `zext_querier_options_t` (no set) no further than its `struct_size`.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_querier_options_default(options: *mut zext_querier_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), RULED_DEFAULTS) };
}

/// The options of `zext_liveliness_declare_token` beside upstream's, read from a struct the program sized
/// (`crate::sized_in`): the set of links the token is announced on.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_liveliness_token_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The set of links; one of no slot states none.
    pub links: zext_link_set_t,
    /// How the set is read (`ZEXT_LINK_RULE_*`, `entity-link-rules`): zero for the reading with
    /// no rule, either name of a link admitting it, which a struct of a program built before the
    /// member reads.
    pub link_rule: zext_link_rule_t,
    /// Zero.
    pub reserved_rule: [u8; 6],
}

impl Default for zext_liveliness_token_options_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            links: zext_link_set_t { slots: 0 },
            link_rule: 0,
            reserved_rule: [0; 6],
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its defaults: no set and no
// rule. `link_rule` was added past the struct as it was made, so a program built before it hands
// the base and is read with no rule.
crate::sized_in::sized_in!(unsafe zext_liveliness_token_options_t, reserved: [
    reserved_size,
    reserved_rule,
]);

declare_options!(zext_liveliness_token_options_t, ruled, hears: false);

/// Write the defaults of `zext_liveliness_token_options_t` (no set, no rule) no further than its `struct_size`.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_token_options_default(
    options: *mut zext_liveliness_token_options_t,
) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), RULED_DEFAULTS) };
}

/// The options of `zext_liveliness_declare_subscriber` beside upstream's, read from a struct the program sized
/// (`crate::sized_in`): the set of links the liveliness subscriber is declared on, which it hears alone.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_liveliness_subscriber_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The set of links; one of no slot states none.
    pub links: zext_link_set_t,
}

impl Default for zext_liveliness_subscriber_options_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            links: zext_link_set_t { slots: 0 },
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its defaults: no set.
crate::sized_in::sized_in!(unsafe zext_liveliness_subscriber_options_t, reserved: [reserved_size]);

declare_options!(zext_liveliness_subscriber_options_t, plain);

/// Write the defaults of `zext_liveliness_subscriber_options_t` (no set) no further than its `struct_size`.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_subscriber_options_default(
    options: *mut zext_liveliness_subscriber_options_t,
) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), STATED_DEFAULTS) };
}

/// The options of `zext_declare_keyexpr` beside upstream's, read from a struct the program sized
/// (`crate::sized_in`): the set of links the declaration is told to.
#[cfg(feature = "keyexpr-on-links")]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_keyexpr_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The set of links; one of no slot states none.
    pub links: zext_link_set_t,
}

#[cfg(feature = "keyexpr-on-links")]
impl Default for zext_keyexpr_options_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            links: zext_link_set_t { slots: 0 },
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its defaults: no set.
#[cfg(feature = "keyexpr-on-links")]
crate::sized_in::sized_in!(unsafe zext_keyexpr_options_t, reserved: [reserved_size]);

#[cfg(feature = "keyexpr-on-links")]
declare_options!(zext_keyexpr_options_t, plain);

/// Write the defaults of `zext_keyexpr_options_t` (no set) no further than its `struct_size`.
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[cfg(feature = "keyexpr-on-links")]
#[no_mangle]
pub unsafe extern "C" fn zext_keyexpr_options_default(options: *mut zext_keyexpr_options_t) {
    // SAFETY: the caller's.
    unsafe { crate::option_defaults::write_defaults(options.cast(), STATED_DEFAULTS) };
}

/// `z_declare_keyexpr`, the declaration told to the nodes behind the links `ext` states only
/// (none for every link): a declaration apart from one of the same key on other links or on none,
/// shared by a later declaration of the key on the same set alone. An entity declared on the key
/// names it by the declaration only where the entity's own set lies within this one, and a put or a
/// get, which may go to any link, names the key whole. `declared` is written on `Z_OK` alone. NULL
/// `ext` is `z_declare_keyexpr`.
///
/// # Safety
/// As `z_declare_keyexpr`; `ext` must be null or options of their `struct_size`.
#[cfg(feature = "keyexpr-on-links")]
#[no_mangle]
pub unsafe extern "C" fn zext_declare_keyexpr(
    zs: *const z_loaned_session_t,
    declared: *mut z_owned_keyexpr_t,
    keyexpr: *const z_loaned_keyexpr_t,
    ext: *const zext_keyexpr_options_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe { keyexpr_on(zs, declared, keyexpr, ext) }
}

/// [`zext_declare_keyexpr`], which its upstream twin asks for too, stating no set.
///
/// # Safety
/// As [`zext_declare_keyexpr`]'s.
// Out of line: the one body both doors enter. Not the exported name itself: a call of one goes
// through the image's address table.
#[cfg(feature = "keyexpr-on-links")]
#[inline(never)]
pub(crate) unsafe fn keyexpr_on(
    zs: *const z_loaned_session_t,
    declared: *mut z_owned_keyexpr_t,
    keyexpr: *const z_loaned_keyexpr_t,
    ext: *const zext_keyexpr_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            crate::keyexpr::declare_keyexpr_on(
                zs,
                declared,
                keyexpr,
                stated_in(zs, ext.cast(), zext_keyexpr_options_t::SHAPE),
            )
        }
    })
}

/// `z_declare_subscriber`, limited to the links `ext` states (none for no limit): declared to
/// the nodes behind those links only, and hearing nothing that arrives over the others. The
/// closure is consumed on every path and a refused declaration leaves `subscriber` null. NULL
/// `ext` is `z_declare_subscriber`.
///
/// # Safety
/// As `z_declare_subscriber`; `ext` must be null or options of their `struct_size`.
#[no_mangle]
pub unsafe extern "C" fn zext_declare_subscriber(
    zs: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *const z_subscriber_options_t,
    ext: *const zext_subscriber_options_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe { subscriber_on(zs, subscriber, keyexpr, callback, options, ext) }
}

/// [`zext_declare_subscriber`], which its upstream twin asks for too, stating no set.
///
/// # Safety
/// As [`zext_declare_subscriber`]'s.
// Out of line: the one body both doors enter. Not the exported name itself: a call of one goes
// through the image's address table.
#[inline(never)]
pub(crate) unsafe fn subscriber_on(
    zs: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *const z_subscriber_options_t,
    ext: *const zext_subscriber_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            crate::door::declare_stated(
                &crate::pubsub::SUBSCRIBER,
                crate::pubsub::SUBSCRIBER_MOVES,
                zs,
                subscriber.cast(),
                keyexpr,
                callback.cast(),
                options.cast(),
                crate::door::Stated::on(&stated_in(
                    zs,
                    ext.cast(),
                    zext_subscriber_options_t::SHAPE,
                )),
            )
        }
    })
}

/// `z_declare_queryable`, limited to the links `ext` states (none for no limit), as
/// [`zext_declare_subscriber`] limits a subscriber: it answers no query that arrives over another
/// link. NULL `ext` is `z_declare_queryable`.
///
/// # Safety
/// As `z_declare_queryable`; `ext` must be null or options of their `struct_size`.
#[no_mangle]
pub unsafe extern "C" fn zext_declare_queryable(
    zs: *const z_loaned_session_t,
    queryable: *mut z_owned_queryable_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *const z_queryable_options_t,
    ext: *const zext_queryable_options_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe { queryable_on(zs, queryable, keyexpr, callback, options, ext) }
}

/// [`zext_declare_queryable`], which its upstream twin asks for too, stating no set.
///
/// # Safety
/// As [`zext_declare_queryable`]'s.
// Out of line: the one body both doors enter. Not the exported name itself: a call of one goes
// through the image's address table.
#[inline(never)]
pub(crate) unsafe fn queryable_on(
    zs: *const z_loaned_session_t,
    queryable: *mut z_owned_queryable_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_query_t,
    options: *const z_queryable_options_t,
    ext: *const zext_queryable_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            crate::door::declare_stated(
                &crate::query::QUERYABLE,
                crate::query::QUERYABLE_MOVES,
                zs,
                queryable.cast(),
                keyexpr,
                callback.cast(),
                options.cast(),
                crate::door::Stated::on(&stated_in(
                    zs,
                    ext.cast(),
                    zext_queryable_options_t::SHAPE,
                )),
            )
        }
    })
}

/// `z_liveliness_declare_token`, limited to the links `ext` states (none for no limit): the token
/// is announced to the nodes behind those links only. A refused declaration leaves `token` null.
/// NULL `ext` is `z_liveliness_declare_token`.
///
/// # Safety
/// As `z_liveliness_declare_token`; `ext` must be null or options of their `struct_size`.
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_declare_token(
    zs: *const z_loaned_session_t,
    token: *mut z_owned_liveliness_token_t,
    keyexpr: *const z_loaned_keyexpr_t,
    _options: *const z_liveliness_token_options_t,
    ext: *const zext_liveliness_token_options_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe { token_on(zs, token, keyexpr, _options, ext) }
}

/// [`zext_liveliness_declare_token`], which its upstream twin asks for too, stating no set.
///
/// # Safety
/// As [`zext_liveliness_declare_token`]'s.
// Out of line: the one body both doors enter. Not the exported name itself: a call of one goes
// through the image's address table.
#[inline(never)]
pub(crate) unsafe fn token_on(
    zs: *const z_loaned_session_t,
    token: *mut z_owned_liveliness_token_t,
    keyexpr: *const z_loaned_keyexpr_t,
    _options: *const z_liveliness_token_options_t,
    ext: *const zext_liveliness_token_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            crate::door::declare_stated(
                &crate::liveliness::TOKEN,
                crate::liveliness::TOKEN_MOVES,
                zs,
                token.cast(),
                keyexpr,
                core::ptr::null_mut(),
                core::ptr::null(),
                crate::door::Stated::on(&stated_in(
                    zs,
                    ext.cast(),
                    zext_liveliness_token_options_t::SHAPE,
                )),
            )
        }
    })
}

/// `z_liveliness_declare_subscriber`, limited to the links `ext` states (none for no limit): its
/// interest is declared to the nodes behind those links only, and it hears no token that arrives
/// over another link. The closure is consumed on every path and a refused declaration leaves
/// `subscriber` null. NULL `ext` is `z_liveliness_declare_subscriber`.
///
/// # Safety
/// As `z_liveliness_declare_subscriber`; `ext` must be null or options of their `struct_size`.
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_declare_subscriber(
    zs: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_liveliness_subscriber_options_t,
    ext: *const zext_liveliness_subscriber_options_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe { liveliness_subscriber_on(zs, subscriber, keyexpr, callback, options, ext) }
}

/// [`zext_liveliness_declare_subscriber`], which its upstream twin asks for too, stating no set.
///
/// # Safety
/// As [`zext_liveliness_declare_subscriber`]'s.
// Out of line: the one body both doors enter. Not the exported name itself: a call of one goes
// through the image's address table.
#[inline(never)]
pub(crate) unsafe fn liveliness_subscriber_on(
    zs: *const z_loaned_session_t,
    subscriber: *mut z_owned_subscriber_t,
    keyexpr: *const z_loaned_keyexpr_t,
    callback: *mut z_moved_closure_sample_t,
    options: *mut z_liveliness_subscriber_options_t,
    ext: *const zext_liveliness_subscriber_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            crate::door::declare_stated(
                &crate::liveliness::LIVELINESS_SUBSCRIBER,
                crate::liveliness::LIVELINESS_SUBSCRIBER_MOVES,
                zs,
                subscriber.cast(),
                keyexpr,
                callback.cast(),
                options.cast_const().cast(),
                crate::door::Stated::on(&stated_in(
                    zs,
                    ext.cast(),
                    zext_liveliness_subscriber_options_t::SHAPE,
                )),
            )
        }
    })
}

/// `z_declare_querier`, every get through the querier limited to the links `ext` states (none for
/// no limit). The options' moved encoding is consumed on every path and a refused declaration
/// leaves `querier` null. NULL `ext` is `z_declare_querier`.
///
/// # Safety
/// As `z_declare_querier`; `ext` must be null or options of their `struct_size`.
#[no_mangle]
pub unsafe extern "C" fn zext_declare_querier(
    zs: *const z_loaned_session_t,
    querier: *mut z_owned_querier_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *mut z_querier_options_t,
    ext: *const zext_querier_options_t,
) -> ZResult {
    // SAFETY: the caller's.
    unsafe { querier_on(zs, querier, keyexpr, options, ext) }
}

/// [`zext_declare_querier`], which its upstream twin asks for too, stating no set.
///
/// # Safety
/// As [`zext_declare_querier`]'s.
// Out of line: the one body both doors enter. Not the exported name itself: a call of one goes
// through the image's address table.
#[inline(never)]
pub(crate) unsafe fn querier_on(
    zs: *const z_loaned_session_t,
    querier: *mut z_owned_querier_t,
    keyexpr: *const z_loaned_keyexpr_t,
    options: *mut z_querier_options_t,
    ext: *const zext_querier_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe {
            crate::door::declare_stated(
                &crate::querier::QUERIER,
                crate::querier::QUERIER_MOVES,
                zs,
                querier.cast(),
                keyexpr,
                core::ptr::null_mut(),
                options.cast_const().cast(),
                crate::door::Stated::on(&stated_in(zs, ext.cast(), zext_querier_options_t::SHAPE)),
            )
        }
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A set is the slots it names, each named once, and `zext_link_set_from_slots` refuses no slot
    /// and a slot past 63, leaving `out` as it was. Turned red by a set that drops a slot, or by an
    /// empty set or slot 64 written as a set.
    #[test]
    fn a_set_is_made_of_the_slots_it_names_and_refused_empty_or_past_63() {
        let mut out = zext_link_set_t { slots: 0xAA };
        let named = [0u8, 32, 63, 32];
        // SAFETY: live values of this frame.
        unsafe {
            assert_eq!(
                zext_link_set_from_slots(&mut out, named.as_ptr(), named.len()),
                Z_OK
            );
            assert_eq!(out.slots, 1 | (1 << 32) | (1 << 63));
            let mut kept = zext_link_set_t { slots: 0xAA };
            assert_eq!(
                zext_link_set_from_slots(&mut kept, named.as_ptr(), 0),
                Z_EINVAL,
                "no slot is no set"
            );
            assert_eq!(
                zext_link_set_from_slots(&mut kept, [1u8, 64].as_ptr(), 2),
                Z_EINVAL,
                "slot 64 is past the slots"
            );
            assert_eq!(kept.slots, 0xAA, "a refusal writes nothing");
            assert_eq!(
                zext_link_set_from_slots(&mut kept, core::ptr::null(), 1),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_link_set_from_slots(core::ptr::null_mut(), named.as_ptr(), 1),
                Z_ERR_NULL
            );
        }
    }

    /// A set of no slot, the member's default, states none whatever the session; a set is admitted
    /// on the session after it is read, a missing session `Z_ERR_NULL`; options the size rule
    /// refuses are refused before the session is read. Turned red by a set of no slot taken as a
    /// refusal (`links_on`), or by options read past a short `struct_size` (`stated_on`).
    #[test]
    fn a_set_of_no_slot_states_none_and_a_missing_session_is_refused() {
        assert_eq!(restriction_of(&zext_link_set_t { slots: 0 }), Err(Z_EINVAL));
        assert_eq!(
            restriction_of(&zext_link_set_t {
                slots: 1 | (1 << 32)
            }),
            Ok(LinkRestriction::only([0, 32]).expect("two slots"))
        );
        let short = zext_subscriber_options_t {
            struct_size: core::mem::size_of::<usize>(),
            ..zext_subscriber_options_t::on(zext_link_set_t { slots: 1 })
        };
        // SAFETY: no session is read but for null; the options are live values of this frame.
        unsafe {
            assert_eq!(
                links_on(core::ptr::null(), zext_link_set_t { slots: 0 }).admitted(),
                Ok(LinkRestriction::Any)
            );
            assert_eq!(
                links_on(core::ptr::null(), zext_link_set_t { slots: 1 }).admitted(),
                Err(Z_ERR_NULL)
            );
            assert_eq!(
                stated_on::<zext_subscriber_options_t>(core::ptr::null(), core::ptr::null())
                    .admitted(),
                Ok(LinkRestriction::Any),
                "no options state no set"
            );
            assert_eq!(
                stated_on(core::ptr::null(), &short).admitted(),
                Err(Z_EINVAL),
                "options short of their base are not read"
            );
        }
        assert_eq!(
            refusal(LinkRestrictionError::PolicyOff),
            ZEXT_ERR_POLICY_OFF
        );
    }

    /// The defaults state no set, written no further than `struct_size`, and each declaring door's
    /// options are read under the size rule. Turned red by a default that states a set, a base
    /// other than the whole struct, or a reserved byte of any door's options taken.
    #[test]
    fn the_declaring_options_keep_the_size_rule() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            RULED_DEFAULTS,
            &zext_subscriber_options_t::default(),
            |a, b| a.links == b.links && a.reserved_size == b.reserved_size,
            // SAFETY: the rule's buffers hold their `struct_size` bytes.
            |at| unsafe { zext_subscriber_options_default(at) },
        );
        crate::sized_options::the_default_writes_no_further_than_its_size(
            RULED_DEFAULTS,
            &zext_querier_options_t::default(),
            |a, b| a.links == b.links && a.reserved_size == b.reserved_size,
            // SAFETY: as above.
            |at| unsafe { zext_querier_options_default(at) },
        );
        crate::sized_options::the_default_writes_no_further_than_its_size(
            RULED_DEFAULTS,
            &zext_queryable_options_t::default(),
            |a, b| a.links == b.links && a.reserved_size == b.reserved_size,
            // SAFETY: as above.
            |at| unsafe { zext_queryable_options_default(at) },
        );
        crate::sized_options::the_default_writes_no_further_than_its_size(
            RULED_DEFAULTS,
            &zext_liveliness_token_options_t::default(),
            |a, b| a.links == b.links && a.reserved_size == b.reserved_size,
            // SAFETY: as above.
            |at| unsafe { zext_liveliness_token_options_default(at) },
        );
        crate::sized_options::the_default_writes_no_further_than_its_size(
            STATED_DEFAULTS,
            &zext_liveliness_subscriber_options_t::default(),
            |a, b| a.links == b.links && a.reserved_size == b.reserved_size,
            // SAFETY: as above.
            |at| unsafe { zext_liveliness_subscriber_options_default(at) },
        );
        #[cfg(feature = "keyexpr-on-links")]
        crate::sized_options::the_default_writes_no_further_than_its_size(
            STATED_DEFAULTS,
            &zext_keyexpr_options_t::default(),
            |a, b| a.links == b.links && a.reserved_size == b.reserved_size,
            // SAFETY: as above.
            |at| unsafe { zext_keyexpr_options_default(at) },
        );
        fn read<T: DeclareOptions>(at: *const T) -> ZResult {
            // SAFETY: as above, and no session.
            let read = unsafe { stated_on(core::ptr::null(), at) };
            read.admitted().map_or_else(|code| code, |_| Z_OK)
        }
        use crate::sized_in::the_size_rule_holds;
        the_size_rule_holds::<zext_subscriber_options_t>(&Default::default(), Z_OK, read);
        the_size_rule_holds::<zext_queryable_options_t>(&Default::default(), Z_OK, read);
        the_size_rule_holds::<zext_querier_options_t>(&Default::default(), Z_OK, read);
        the_size_rule_holds::<zext_liveliness_token_options_t>(&Default::default(), Z_OK, read);
        the_size_rule_holds::<zext_liveliness_subscriber_options_t>(
            &Default::default(),
            Z_OK,
            read,
        );
        #[cfg(feature = "keyexpr-on-links")]
        the_size_rule_holds::<zext_keyexpr_options_t>(&Default::default(), Z_OK, read);
        for defaults in [
            zext_liveliness_token_options_t::default().links,
            zext_liveliness_subscriber_options_t::default().links,
            zext_queryable_options_t::default().links,
        ] {
            assert_eq!(defaults.slots, 0, "no set");
        }
    }

    /// A program built before `link_rule` hands the struct short of it, whatever lies past its
    /// `struct_size`, and is read with no rule: its set by either name of a link, as it was. A
    /// reserved byte of the rule set is refused by name, as every reserved byte is. Turned red by a
    /// base past `link_rule` (an old struct refused `Z_EINVAL`), a read past `struct_size` (the rule
    /// behind it taken), or a `reserved_zero` that skips `reserved_rule`.
    #[test]
    fn an_old_struct_reads_no_rule_and_a_reserved_byte_of_it_is_refused() {
        use wz_session_core::link_restriction::EntityLinks;
        fn old<T: DeclareOptions>(mut full: T) -> T {
            // SAFETY: `struct_size` is the struct's first member, a `usize` (`SizedIn`).
            unsafe {
                core::ptr::from_mut(&mut full)
                    .cast::<usize>()
                    .write(T::BASE)
            };
            full
        }
        let subscriber = old(zext_subscriber_options_t {
            link_rule: 0xFF,
            ..zext_subscriber_options_t::default()
        });
        let querier = old(zext_querier_options_t {
            link_rule: 0xFF,
            ..zext_querier_options_t::default()
        });
        let queryable = old(zext_queryable_options_t {
            link_rule: 0xFF,
            ..zext_queryable_options_t::default()
        });
        let token = old(zext_liveliness_token_options_t {
            link_rule: 0xFF,
            ..zext_liveliness_token_options_t::default()
        });
        assert_eq!(
            crate::struct_bases::zext_subscriber_options_t,
            core::mem::offset_of!(zext_subscriber_options_t, link_rule),
            "the base ends where the rule starts"
        );
        // SAFETY: no session is read but for null; the options are live values of this frame.
        unsafe {
            for read in [
                stated_on(core::ptr::null(), &subscriber),
                stated_on(core::ptr::null(), &querier),
                stated_on(core::ptr::null(), &queryable),
                stated_on(core::ptr::null(), &token),
            ] {
                assert_eq!(
                    read.admitted_links(),
                    Ok(EntityLinks::ANY),
                    "no rule, no set"
                );
            }
            let reserved = zext_subscriber_options_t {
                reserved_rule: [0, 0, 0, 0, 0, 1],
                ..zext_subscriber_options_t::default()
            };
            assert_eq!(
                stated_on(core::ptr::null(), &reserved).admitted(),
                Err(ZEXT_ERR_UNSUPPORTED)
            );
        }
    }

    /// Every declaring door's options are read as the one head, each by its own shape: a set stated
    /// in each is read before the session, none in its defaults; and a byte past options without a
    /// rule is a field this build does not have, not a rule. Turned red by a shape that reads
    /// options without a rule as far as the head's rule, or a door's set read off another offset.
    #[test]
    fn each_declaring_doors_options_are_read_as_the_one_head() {
        fn reads<T: DeclareOptions>() {
            let one = zext_link_set_t { slots: 1 };
            // SAFETY: no session is read but for null; the options are live values of this frame.
            unsafe {
                assert_eq!(
                    stated_on(core::ptr::null(), &T::on(one)).admitted(),
                    Err(Z_ERR_NULL),
                    "the set is read, then the session"
                );
                assert_eq!(
                    stated_on(core::ptr::null(), &T::default()).admitted(),
                    Ok(LinkRestriction::Any),
                    "the defaults state no set"
                );
            }
        }
        reads::<zext_subscriber_options_t>();
        reads::<zext_queryable_options_t>();
        reads::<zext_querier_options_t>();
        reads::<zext_liveliness_token_options_t>();
        reads::<zext_liveliness_subscriber_options_t>();
        #[cfg(feature = "keyexpr-on-links")]
        reads::<zext_keyexpr_options_t>();
        #[cfg(feature = "entity-link-rules")]
        {
            use wz_session_core::link_restriction::LinkRule;
            /// Options without a rule, longer by the bytes the head's rule takes.
            #[repr(C)]
            struct Longer {
                options: zext_liveliness_subscriber_options_t,
                past: [u8; 8],
            }
            let longer = Longer {
                options: zext_liveliness_subscriber_options_t {
                    struct_size: core::mem::size_of::<Longer>(),
                    ..zext_liveliness_subscriber_options_t::default()
                },
                past: u64::from(LinkRule::PATH_AND_PEERS).to_ne_bytes(),
            };
            // SAFETY: as above; `longer` holds the `struct_size` bytes its options declare.
            let read = unsafe {
                stated_on(
                    core::ptr::null(),
                    core::ptr::from_ref(&longer).cast::<zext_liveliness_subscriber_options_t>(),
                )
            };
            assert_eq!(read.admitted(), Err(ZEXT_ERR_UNSUPPORTED));
        }
    }

    /// A rule's bits are judged before the session is read: a bit no rule names is refused by
    /// name, the registered peers alone without the two conditions and every link heard by an
    /// entity that hears nothing are `Z_EINVAL`; a rule the bits can be is read on a session, a
    /// missing one `Z_ERR_NULL`. Turned red by a door that reads the session first, or answers a
    /// rule it cannot be as one it does not know.
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn a_rules_bits_are_judged_before_the_session() {
        use wz_session_core::link_restriction::LinkRule;
        let one = zext_link_set_t { slots: 1 };
        // SAFETY: no session is read but for null.
        unsafe {
            assert_eq!(
                ruled_on(core::ptr::null(), one, 1 << 7, true).admitted(),
                Err(ZEXT_ERR_UNSUPPORTED)
            );
            assert_eq!(
                ruled_on(core::ptr::null(), one, LinkRule::HEAR_ALL | 1 << 8, true).admitted(),
                Err(ZEXT_ERR_UNSUPPORTED)
            );
            assert_eq!(
                ruled_on(core::ptr::null(), one, LinkRule::REGISTERED_ONLY, true).admitted(),
                Err(Z_EINVAL)
            );
            assert_eq!(
                ruled_on(core::ptr::null(), one, LinkRule::HEAR_ALL, false).admitted(),
                Err(Z_EINVAL)
            );
            assert_eq!(
                ruled_on(core::ptr::null(), one, LinkRule::HEAR_ALL, true).admitted(),
                Err(Z_ERR_NULL)
            );
            assert_eq!(
                ruled_on(core::ptr::null(), one, LinkRule::PATH_AND_PEERS, false).admitted(),
                Err(Z_ERR_NULL)
            );
        }
        let rule = zext_subscriber_options_t {
            link_rule: LinkRule::HEAR_ALL,
            ..zext_subscriber_options_t::default()
        };
        let queryable = zext_queryable_options_t {
            link_rule: LinkRule::HEAR_ALL,
            ..zext_queryable_options_t::default()
        };
        // SAFETY: as above; the options are live values of this frame.
        unsafe {
            assert_eq!(
                stated_on(core::ptr::null(), &rule).admitted(),
                Err(Z_ERR_NULL),
                "a subscriber may hear every link"
            );
            assert_eq!(
                stated_on(core::ptr::null(), &queryable).admitted(),
                Err(Z_EINVAL),
                "a queryable hears nothing"
            );
        }
    }

    /// Every link is stated alone: with a slot beside it, or with another rule, it is `Z_EINVAL`
    /// before the session is read, of a token as of a subscriber; stated alone it is read on a
    /// session, a missing one `Z_ERR_NULL`. Turned red by a door that takes a set beside the rule
    /// (`ruled_on`), or a token's options read without their rule.
    #[cfg(feature = "entity-link-rules")]
    #[test]
    fn every_link_is_stated_with_no_set_and_no_other_rule() {
        use wz_session_core::link_restriction::LinkRule;
        for (slots, link_rule, expected) in [
            (0, LinkRule::EVERY_LINK, Err(Z_ERR_NULL)),
            (1, LinkRule::EVERY_LINK, Err(Z_EINVAL)),
            (
                0,
                LinkRule::EVERY_LINK | LinkRule::PATH_AND_PEERS,
                Err(Z_EINVAL),
            ),
        ] {
            let links = zext_link_set_t { slots };
            let token = zext_liveliness_token_options_t {
                link_rule,
                ..zext_liveliness_token_options_t::on(links)
            };
            let subscriber = zext_subscriber_options_t {
                link_rule,
                ..zext_subscriber_options_t::on(links)
            };
            // SAFETY: no session is read but for null; the options are live values of this frame.
            let (token, subscriber) = unsafe {
                (
                    stated_on(core::ptr::null(), &token).admitted(),
                    stated_on(core::ptr::null(), &subscriber).admitted(),
                )
            };
            assert_eq!(token, expected, "a token: {slots} {link_rule}");
            assert_eq!(subscriber, expected, "a subscriber: {slots} {link_rule}");
        }
    }

    /// A build without rules refuses one by name before anything else is read, and reads a struct
    /// that states none as it did. Turned red by a build that steps over the member.
    #[cfg(not(feature = "entity-link-rules"))]
    #[test]
    fn a_build_without_rules_refuses_one_by_name() {
        let ruled = zext_querier_options_t {
            link_rule: 1,
            ..zext_querier_options_t::default()
        };
        // SAFETY: no session is read but for null; the options are live values of this frame.
        unsafe {
            assert_eq!(
                stated_on(core::ptr::null(), &ruled).admitted(),
                Err(ZEXT_ERR_UNSUPPORTED)
            );
            assert_eq!(
                stated_on(core::ptr::null(), &zext_querier_options_t::default()).admitted(),
                Ok(LinkRestriction::Any)
            );
        }
    }

    /// The doors over sessions of the cooperative engine in the simulated world, each stating its
    /// `entity-link-restriction` and room for the entities the tests hold.
    #[cfg(all(
        feature = "peer",
        feature = "config-policy",
        feature = "config-limits",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "connectivity",
        feature = "time-base"
    ))]
    pub(crate) mod sessions {
        use core::ffi::{c_void, CStr};
        use core::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        use super::super::*;
        use crate::abi::z_loaned_keyexpr_t;
        use crate::config_policy::zext_config_set_policy;
        use crate::pubsub::z_owned_publisher_t;
        use crate::{
            z_bytes_copy_from_str, z_bytes_move, z_closure_query, z_closure_query_move,
            z_closure_reply, z_closure_reply_move, z_closure_sample, z_closure_sample_move,
            z_declare_subscriber, z_loaned_config_t, z_owned_bytes_t, z_owned_closure_query_t,
            z_owned_closure_reply_t, z_owned_closure_sample_t, z_publisher_drop, z_publisher_loan,
            z_publisher_move, z_publisher_put, z_put, z_session_loan, z_subscriber_drop,
            z_subscriber_move, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
        };

        pub(crate) use crate::sim_world::{Node, World};

        /// A session of `world`, listening when `key` is `Z_CONFIG_LISTEN_KEY` and dialling the
        /// listener otherwise, its `entity-link-restriction` stated `value`, which the test
        /// build's domain holds both values of, and room for the entities a test holds at once
        /// ([`state`]).
        pub(crate) fn open(world: &Arc<World>, key: u8, value: &'static CStr) -> Node {
            // SAFETY: the world hands the statement the config of its next open, loaned.
            world.configure_next_open(move |config| unsafe { state(config, value) });
            if key == Z_CONFIG_LISTEN_KEY {
                world.listening()
            } else {
                world.dialling()
            }
        }

        /// State in `config` an `entity-link-restriction` of `value` and room for four
        /// subscribers, four publishers and the keys they declare, past the one subscriber a session
        /// of this ABI opens with (`[limit.pico_open]` of `MAX_SUBSCRIPTIONS`).
        ///
        /// # Safety
        /// `config` is a loaned config of this library, held mutably.
        pub(crate) unsafe fn state(config: *mut z_loaned_config_t, value: &CStr) {
            assert_eq!(
                zp_config_insert(
                    config,
                    crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
                    c"MAX_SUBSCRIPTIONS=4,MAX_PUBLISHERS=4,MAX_DECLARED_KEYEXPRS=8".as_ptr(),
                ),
                Z_OK
            );
            assert_eq!(
                zext_config_set_policy(config, c"entity-link-restriction".as_ptr(), value.as_ptr()),
                Z_OK,
                "the test build's domain of entity-link-restriction holds {value:?}"
            );
        }

        pub(crate) unsafe extern "C" fn count_drop(context: *mut c_void) {
            (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
        }

        pub(crate) unsafe extern "C" fn count_sample(
            _sample: *const crate::z_loaned_sample_t,
            context: *mut c_void,
        ) {
            (*context.cast::<AtomicUsize>()).fetch_add(1, Ordering::SeqCst);
        }

        pub(crate) fn key(text: &'static str) -> z_loaned_keyexpr_t {
            z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len())
        }

        /// Whether the bytes of `block` are all zero: the null state a refused declaration leaves.
        pub(crate) fn is_null<T>(block: &T) -> bool {
            // SAFETY: `block` is a live value of `size_of::<T>()` bytes, read as bytes.
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    core::ptr::from_ref(block).cast::<u8>(),
                    core::mem::size_of::<T>(),
                )
            };
            bytes.iter().all(|byte| *byte == 0)
        }

        /// On a session whose `entity-link-restriction` is off every door refuses a set by name
        /// (`ZEXT_ERR_POLICY_OFF`), consumes what the call moved in (each closure dropped once)
        /// and leaves its out-parameter null; a value of no slot is `Z_EINVAL`. The CONTROL is
        /// the subscriber door handed no set, which declares as `z_declare_subscriber` does.
        /// Turned red by a door that reads no admission (`stated_on`), or a refusal that keeps
        /// the closure.
        #[test]
        fn every_door_refuses_a_set_while_the_policy_is_off() {
            // SAFETY: every pointer is to a live value of this frame; each owned block starts null.
            unsafe {
                let world = World::new();
                let session = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
                let zs = z_session_loan(&*session);
                let one = zext_link_set_t { slots: 1 };
                let key = key("demo/links/off");
                let drops = AtomicUsize::new(0);
                let ctx = core::ptr::from_ref(&drops).cast_mut().cast::<c_void>();

                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, None, Some(count_drop), ctx),
                    Z_OK
                );
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_subscriber(
                        zs,
                        &mut subscriber,
                        &key,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                        &zext_subscriber_options_t::on(one),
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert!(is_null(&subscriber), "a refused subscriber is left null");
                assert_eq!(drops.load(Ordering::SeqCst), 1, "its closure dropped once");

                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, None, Some(count_drop), ctx),
                    Z_OK
                );
                let short = zext_subscriber_options_t {
                    struct_size: core::mem::size_of::<usize>(),
                    ..zext_subscriber_options_t::on(one)
                };
                assert_eq!(
                    zext_declare_subscriber(
                        zs,
                        &mut subscriber,
                        &key,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                        &short,
                    ),
                    Z_EINVAL,
                    "options short of their base"
                );
                assert_eq!(drops.load(Ordering::SeqCst), 2);

                let mut closure: z_owned_closure_query_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_query(&mut closure, None, Some(count_drop), ctx),
                    Z_OK
                );
                let mut queryable: z_owned_queryable_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_queryable(
                        zs,
                        &mut queryable,
                        &key,
                        z_closure_query_move(&mut closure),
                        core::ptr::null(),
                        &zext_queryable_options_t::on(one),
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert!(is_null(&queryable));
                assert_eq!(drops.load(Ordering::SeqCst), 3);

                let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
                assert_eq!(
                    zext_liveliness_declare_token(
                        zs,
                        &mut token,
                        &key,
                        core::ptr::null(),
                        &zext_liveliness_token_options_t::on(one),
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert!(is_null(&token));
                #[cfg(feature = "entity-link-rules")]
                {
                    use wz_session_core::link_restriction::LinkRule;
                    assert_eq!(
                        zext_liveliness_declare_token(
                            zs,
                            &mut token,
                            &key,
                            core::ptr::null(),
                            &zext_liveliness_token_options_t {
                                link_rule: LinkRule::EVERY_LINK,
                                ..zext_liveliness_token_options_t::default()
                            },
                        ),
                        ZEXT_ERR_POLICY_OFF,
                        "a rule is admitted as a set is"
                    );
                    assert!(is_null(&token));
                }

                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, None, Some(count_drop), ctx),
                    Z_OK
                );
                let mut alive: z_owned_subscriber_t = core::mem::zeroed();
                assert_eq!(
                    zext_liveliness_declare_subscriber(
                        zs,
                        &mut alive,
                        &key,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null_mut(),
                        &zext_liveliness_subscriber_options_t::on(one),
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert!(is_null(&alive));
                assert_eq!(drops.load(Ordering::SeqCst), 4);

                let mut querier: z_owned_querier_t = core::mem::zeroed();
                assert_eq!(
                    zext_declare_querier(
                        zs,
                        &mut querier,
                        &key,
                        core::ptr::null_mut(),
                        &zext_querier_options_t::on(one),
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert!(is_null(&querier));

                let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_reply(&mut closure, None, Some(count_drop), ctx),
                    Z_OK
                );
                assert_eq!(
                    crate::get_end::zext_get(
                        zs,
                        &key,
                        core::ptr::null(),
                        z_closure_reply_move(&mut closure),
                        core::ptr::null_mut(),
                        &crate::get_end::zext_get_options_t {
                            links: one,
                            ..crate::get_end::zext_get_options_t::default()
                        },
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert_eq!(drops.load(Ordering::SeqCst), 5, "the get reported over");

                let mut payload: z_owned_bytes_t = core::mem::zeroed();
                assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                assert_eq!(
                    crate::publication::zext_put(
                        zs,
                        &key,
                        z_bytes_move(&mut payload),
                        core::ptr::null(),
                        &crate::publication::zext_put_options_t {
                            links: one,
                            ..crate::publication::zext_put_options_t::default()
                        },
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                #[cfg(feature = "publication-reached-targets")]
                assert_eq!(
                    crate::publication::zext_delete(
                        zs,
                        &key,
                        core::ptr::null(),
                        &crate::publication::zext_delete_options_t {
                            links: one,
                            ..crate::publication::zext_delete_options_t::default()
                        },
                    ),
                    ZEXT_ERR_POLICY_OFF
                );

                let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                assert_eq!(
                    crate::publication::zext_declare_publisher(
                        zs,
                        &mut publisher,
                        &key,
                        core::ptr::null(),
                        &crate::publication::zext_publisher_options_t {
                            links: one,
                            ..crate::publication::zext_publisher_options_t::default()
                        },
                    ),
                    ZEXT_ERR_POLICY_OFF
                );
                assert!(is_null(&publisher), "a refused publisher is left null");

                // CONTROL: no set is the upstream call.
                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, None, Some(count_drop), ctx),
                    Z_OK
                );
                assert_eq!(
                    zext_declare_subscriber(
                        zs,
                        &mut subscriber,
                        &key,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                        &zext_subscriber_options_t::default(),
                    ),
                    Z_OK,
                    "CONTROL: options of no set declare"
                );
                assert!(!is_null(&subscriber));
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                assert_eq!(drops.load(Ordering::SeqCst), 6);
                world.end([session]);
            }
        }

        /// A session that dialled a listening one holds that link as slot 0: its subscriber on
        /// slot 0 hears the listener's put and its subscriber on a port's slot does not, and its put on
        /// a port's slot reaches no subscriber of the listener while its put on slot 0 does. The CONTROL
        /// is the put on slot 0, sent after the one on a port's slot on the one link the two share, so
        /// the one on a port's slot would have arrived first. Turned red by a door whose set does not
        /// reach the engine (`declare_by`'s `links`, `write_family`'s `opts.links`), or by a
        /// dialled link numbered other than slot 0. A publisher on each slot does the same for every
        /// put of it, turned red by a set its write filter does not keep
        /// (`limit_write_filter_links`) or a put that does not read it (`link_sets::of_put`), and so
        /// does a delete on each slot, turned red by a delete whose set is not read
        /// (`zext_delete_options_t::members`).
        #[test]
        fn a_set_on_the_dialled_slot_reaches_the_peer_and_one_on_another_slot_does_not() {
            let world = World::new();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let listener = open(&world, Z_CONFIG_LISTEN_KEY, c"off");
                let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
                let (dialled, other) = (AtomicUsize::new(0), AtomicUsize::new(0));
                let (to_dialled, to_other) = (AtomicUsize::new(0), AtomicUsize::new(0));
                let counter = |count: &AtomicUsize| -> *mut c_void {
                    core::ptr::from_ref(count).cast_mut().cast()
                };
                let subscribe = |zs: *const z_loaned_session_t,
                                 key: &z_loaned_keyexpr_t,
                                 count: *mut c_void,
                                 links: Option<&zext_link_set_t>| {
                    let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                    assert_eq!(
                        z_closure_sample(&mut closure, Some(count_sample), None, count),
                        Z_OK
                    );
                    let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                    let declared = match links {
                        Some(links) => zext_declare_subscriber(
                            zs,
                            &mut subscriber,
                            key,
                            z_closure_sample_move(&mut closure),
                            core::ptr::null(),
                            &zext_subscriber_options_t::on(*links),
                        ),
                        None => z_declare_subscriber(
                            zs,
                            &mut subscriber,
                            key,
                            z_closure_sample_move(&mut closure),
                            core::ptr::null(),
                        ),
                    };
                    assert_eq!(declared, Z_OK);
                    subscriber
                };
                let slot_0 = zext_link_set_t { slots: 1 };
                // A port's slot: the dialler listens on none.
                let slot_1 = zext_link_set_t {
                    slots: 1 << wz_session_core::link_restriction::LISTENER_SLOTS.start,
                };
                let heard = key("demo/links/heard");
                let mut subscribers = [
                    subscribe(
                        z_session_loan(&*dialler),
                        &heard,
                        counter(&dialled),
                        Some(&slot_0),
                    ),
                    subscribe(
                        z_session_loan(&*dialler),
                        &heard,
                        counter(&other),
                        Some(&slot_1),
                    ),
                    subscribe(
                        z_session_loan(&*listener),
                        &key("demo/links/to-dialled"),
                        counter(&to_dialled),
                        None,
                    ),
                    subscribe(
                        z_session_loan(&*listener),
                        &key("demo/links/to-other"),
                        counter(&to_other),
                        None,
                    ),
                ];
                world.turns_until(
                    "the listener's put to reach the subscriber on slot 0",
                    || {
                        let mut payload: z_owned_bytes_t = core::mem::zeroed();
                        assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                        let _ = z_put(
                            z_session_loan(&*listener),
                            &heard,
                            z_bytes_move(&mut payload),
                            core::ptr::null(),
                        );
                        dialled.load(Ordering::SeqCst) > 0
                    },
                );
                assert_eq!(
                    other.load(Ordering::SeqCst),
                    0,
                    "a port's slot names no link of it"
                );
                world.turns_until("the put on slot 0 to reach the listener", || {
                    for (target, links) in [
                        ("demo/links/to-other", &slot_1),
                        ("demo/links/to-dialled", &slot_0),
                    ] {
                        let mut payload: z_owned_bytes_t = core::mem::zeroed();
                        assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                        // A put whose set names no link of the session reaches nobody, whatever
                        // it answers; the one on slot 0 is sent.
                        let sent = crate::publication::zext_put(
                            z_session_loan(&*dialler),
                            &key(target),
                            z_bytes_move(&mut payload),
                            core::ptr::null(),
                            &crate::publication::zext_put_options_t {
                                links: *links,
                                ..crate::publication::zext_put_options_t::default()
                            },
                        );
                        if core::ptr::eq(links, &slot_0) {
                            assert_eq!(sent, Z_OK);
                        }
                    }
                    to_dialled.load(Ordering::SeqCst) > 0
                });
                assert_eq!(
                    to_other.load(Ordering::SeqCst),
                    0,
                    "the put on a port's slot went nowhere"
                );

                // A delete is limited as a put is.
                #[cfg(feature = "publication-reached-targets")]
                {
                    let (on_dialled, on_other) = (AtomicUsize::new(0), AtomicUsize::new(0));
                    let mut deleted = [
                        subscribe(
                            z_session_loan(&*listener),
                            &key("demo/links/del-dialled"),
                            counter(&on_dialled),
                            None,
                        ),
                        subscribe(
                            z_session_loan(&*listener),
                            &key("demo/links/del-other"),
                            counter(&on_other),
                            None,
                        ),
                    ];
                    world.turns_until("the delete on slot 0 to reach the listener", || {
                        for (target, links) in [
                            ("demo/links/del-other", &slot_1),
                            ("demo/links/del-dialled", &slot_0),
                        ] {
                            let sent = crate::publication::zext_delete(
                                z_session_loan(&*dialler),
                                &key(target),
                                core::ptr::null(),
                                &crate::publication::zext_delete_options_t {
                                    links: *links,
                                    ..crate::publication::zext_delete_options_t::default()
                                },
                            );
                            if core::ptr::eq(links, &slot_0) {
                                assert_eq!(sent, Z_OK);
                            }
                        }
                        on_dialled.load(Ordering::SeqCst) > 0
                    });
                    assert_eq!(
                        on_other.load(Ordering::SeqCst),
                        0,
                        "the delete on a port's slot went nowhere"
                    );
                    for subscriber in &mut deleted {
                        z_subscriber_drop(z_subscriber_move(subscriber));
                    }
                }

                // A publisher keeps its set for every put of it: the one on a port's slot reaches no
                // subscriber of the listener, the one on slot 0, which puts after it, does.
                let (from_dialled, from_other) = (AtomicUsize::new(0), AtomicUsize::new(0));
                let mut listening = [
                    subscribe(
                        z_session_loan(&*listener),
                        &key("demo/links/pub-dialled"),
                        counter(&from_dialled),
                        None,
                    ),
                    subscribe(
                        z_session_loan(&*listener),
                        &key("demo/links/pub-other"),
                        counter(&from_other),
                        None,
                    ),
                ];
                let publish_on = |target: &'static str, links: &zext_link_set_t| {
                    let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                    assert_eq!(
                        crate::publication::zext_declare_publisher(
                            z_session_loan(&*dialler),
                            &mut publisher,
                            &key(target),
                            core::ptr::null(),
                            &crate::publication::zext_publisher_options_t {
                                links: *links,
                                ..crate::publication::zext_publisher_options_t::default()
                            },
                        ),
                        Z_OK
                    );
                    publisher
                };
                let mut publishers = [
                    publish_on("demo/links/pub-other", &slot_1),
                    publish_on("demo/links/pub-dialled", &slot_0),
                ];
                world.turns_until("the publisher on slot 0 to reach the listener", || {
                    for publisher in &publishers {
                        let mut payload: z_owned_bytes_t = core::mem::zeroed();
                        assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                        // A put whose publisher's set names no link of the session reaches
                        // nobody, whatever it answers.
                        let _ = z_publisher_put(
                            z_publisher_loan(publisher),
                            z_bytes_move(&mut payload),
                            core::ptr::null(),
                        );
                    }
                    from_dialled.load(Ordering::SeqCst) > 0
                });
                assert_eq!(
                    from_other.load(Ordering::SeqCst),
                    0,
                    "the publisher on a port's slot reached nobody"
                );
                for publisher in &mut publishers {
                    z_publisher_drop(z_publisher_move(publisher));
                }
                for subscriber in &mut listening {
                    z_subscriber_drop(z_subscriber_move(subscriber));
                }
                for subscriber in &mut subscribers {
                    z_subscriber_drop(z_subscriber_move(subscriber));
                }
                world.end([dialler, listener]);
            }
        }

        /// What one liveliness get heard: the tokens handed to it, and its end.
        #[cfg(all(feature = "get-options", feature = "interest-answer"))]
        #[derive(Default)]
        struct Snapshot {
            tokens: AtomicUsize,
            ended: AtomicUsize,
        }

        #[cfg(all(feature = "get-options", feature = "interest-answer"))]
        unsafe extern "C" fn heard_token(
            _reply: *mut crate::get::z_loaned_reply_t,
            context: *mut c_void,
        ) {
            (*context.cast::<Snapshot>())
                .tokens
                .fetch_add(1, Ordering::SeqCst);
        }

        #[cfg(all(feature = "get-options", feature = "interest-answer"))]
        unsafe extern "C" fn snapshot_ended(context: *mut c_void) {
            (*context.cast::<Snapshot>())
                .ended
                .fetch_add(1, Ordering::SeqCst);
        }

        /// A liveliness get on a set is asked on the links of the set alone: the dialler's
        /// snapshot on a port's slot, which names no link of it, hears none of the listener's token,
        /// and its snapshot on slot 0, asked after it on the one link the dialler has, hears it.
        /// The CONTROL is that second snapshot. Turned red by a door that drops the set
        /// (`zext_liveliness_get`'s `links`, `OnSession::links`), or by a door that asks a
        /// snapshot of every link (`snapshot_on_session`'s `GetOrder::links`). The listener
        /// answers a peer's Interest under its `interest-answer` policy, which zenoh-pico's
        /// unicast session does not, so the build has that policy.
        #[cfg(all(feature = "get-options", feature = "interest-answer"))]
        #[test]
        fn a_liveliness_get_on_a_set_asks_the_links_of_the_set_alone() {
            let world = World::new();
            // SAFETY: every pointer is to a live value of this frame; each snapshot's context
            // outlives its get, which ended before the context goes.
            unsafe {
                // The statement runs within this block: the config of the world's next open, loaned
                // mutably.
                world.configure_next_open(|config| {
                    state(config, c"off");
                    assert_eq!(
                        zext_config_set_policy(config, c"interest-answer".as_ptr(), c"on".as_ptr()),
                        Z_OK,
                        "the listener answers a peer's Interest"
                    );
                });
                let listener = world.listening();
                let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
                let alive = key("demo/links/alive");
                let mut token: crate::liveliness::z_owned_liveliness_token_t = core::mem::zeroed();
                assert_eq!(
                    crate::liveliness::z_liveliness_declare_token(
                        z_session_loan(&*listener),
                        &mut token,
                        &alive,
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                // The tokens the dialler's snapshot on `slots` heard, read once it ended.
                let snapshot = |slots: u64| -> usize {
                    let seen = Snapshot::default();
                    let mut closure: z_owned_closure_reply_t = core::mem::zeroed();
                    assert_eq!(
                        z_closure_reply(
                            &mut closure,
                            Some(heard_token),
                            Some(snapshot_ended),
                            core::ptr::from_ref(&seen).cast_mut().cast(),
                        ),
                        Z_OK
                    );
                    let mut options: crate::liveliness::z_liveliness_get_options_t =
                        core::mem::zeroed();
                    assert_eq!(
                        crate::liveliness::z_liveliness_get_options_default(&mut options),
                        Z_OK
                    );
                    options.timeout_ms = 2_000;
                    assert_eq!(
                        crate::get_end::zext_liveliness_get(
                            z_session_loan(&*dialler),
                            &alive,
                            z_closure_reply_move(&mut closure),
                            &mut options,
                            &crate::get_end::zext_liveliness_get_options_t {
                                links: zext_link_set_t { slots },
                                ..crate::get_end::zext_liveliness_get_options_t::default()
                            },
                        ),
                        Z_OK
                    );
                    world.turns_until("the snapshot to end", || {
                        seen.ended.load(Ordering::SeqCst) > 0
                    });
                    seen.tokens.load(Ordering::SeqCst)
                };
                world.turns_until("a snapshot on slot 0 to hear the listener's token", || {
                    snapshot(1) > 0
                });
                assert_eq!(
                    snapshot(1 << wz_session_core::link_restriction::LISTENER_SLOTS.start),
                    0,
                    "a port's slot names no link of the dialler"
                );
                assert!(
                    snapshot(1) > 0,
                    "CONTROL: the snapshot on slot 0, asked after it, hears the token"
                );
                crate::liveliness::z_liveliness_undeclare_token(
                    crate::liveliness::z_liveliness_token_move(&mut token),
                );
                world.end([dialler, listener]);
            }
        }
    }
}
