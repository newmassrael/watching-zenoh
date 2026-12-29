// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bodies every owned family shares. An owned block is a handle in its first word and inert
//! padding after it, and its null value is all zero bits, so `null`, `take` and `drop` do the same
//! thing for every type but for the block's size and, in `drop`, what lets go of what the handle
//! holds: one body of each, out of line, and each export a call into it.
//!
//! The core compiles this file as its own, named through `crate::abi`; the library of the
//! additional features compiles it again (`wz-capi-pico-ext`, named through its view of the core),
//! so a door's drop of its own type is this one rule in either library.

use core::ffi::c_void;

/// A raw pointer used as an FFI handle slot. Zeroed = "null / not present".
pub(crate) type Handle = *mut c_void;

/// What the bodies every owned family shares read of one type: the bytes of its owned block, what
/// makes it live and what lets go of what it holds. A value, a constant of each type (`facts()` on
/// the owned type): each export hands its fields to the one out-of-line body as immediates, so no
/// type keeps a static of its facts in the image and no export holds a copy of the body.
#[derive(Clone, Copy)]
pub(crate) struct TypeFacts {
    /// The bytes of the owned block.
    pub(crate) size: u16,
    /// What makes a block live, as against the gravestone a move or a drop leaves.
    live: Live,
    /// What lets go of what a live block holds.
    release: Release,
}

/// What makes an owned block live. The gravestone is all zero bits for every type, so the drop of
/// one is the same no-op whichever reading the type needs.
#[derive(Clone, Copy)]
pub(crate) enum Live {
    /// Its first word, the handle, is not null.
    Handle,
    /// Any of its bytes is set: a value the program's own storage holds as the host lays it out
    /// (a mutex, a task, a link), which has no handle word of its own, and a slice's or a
    /// string's payload, whose view a take from a loan empties while its block is still held.
    Bytes,
    /// Every block a pointer names: a value whose release passes over the null parts of a
    /// gravestone (a link's texts), read by none of its bytes, as a value moved as its type
    /// leaves its padding unwritten.
    #[cfg(feature = "connectivity")]
    Parts,
}

/// What lets go of what a live owned block holds.
#[derive(Clone, Copy)]
enum Release {
    /// Nothing: a value that holds nothing to let go of (a closure's, whose program lets its
    /// context go; a transport's).
    None,
    /// What the handle in the block's first word holds, given that word.
    Handle(unsafe fn(*mut c_void)),
    /// What the whole block holds, given the block: an entity's handle, its engine and its row
    /// ([`crate::entity_handle::EntityHandle`]), which no one word names. It answers what the
    /// undeclaration found, as the type's undeclaration door does in zenoh-pico.
    Block(unsafe fn(*mut u8) -> crate::result::ZResult),
}

impl Release {
    /// Let go of what the live block at `obj` holds, answering what was found there.
    ///
    /// # Safety
    /// `obj` points at a live owned block of the type this release lets go of, let go of once.
    #[inline(always)]
    unsafe fn run(self, obj: *mut u8) -> crate::result::ZResult {
        match self {
            Release::Handle(free) => {
                free(obj.cast::<Handle>().read());
                crate::result::Z_OK
            }
            Release::Block(free) => free(obj),
            Release::None => crate::result::Z_OK,
        }
    }
}

impl TypeFacts {
    /// The facts of an owned block of `size` bytes whose first word is its handle and whose null
    /// value is all zero bits. A block too small for its handle, or larger than a `u16` counts,
    /// does not compile, because the facts are a constant.
    pub(crate) const fn of(size: usize, drop: Option<unsafe fn(*mut c_void)>) -> Self {
        assert!(
            size >= core::mem::size_of::<Handle>(),
            "an owned block holds its handle"
        );
        assert!(
            size <= u16::MAX as usize,
            "an owned block's size fits its facts"
        );
        Self {
            size: size as u16,
            live: Live::Handle,
            release: match drop {
                Some(drop) => Release::Handle(drop),
                None => Release::None,
            },
        }
    }

    /// The facts of an owned block of `size` bytes that holds a handle of more than one word,
    /// which `release` lets go of given the whole block (an advanced subscriber's). Its first word
    /// is never null while the handle stands, so the block's null value is all zero bits as every
    /// family's is.
    pub(crate) const fn of_block(
        size: usize,
        release: unsafe fn(*mut u8) -> crate::result::ZResult,
    ) -> Self {
        assert!(
            size <= u16::MAX as usize,
            "an owned block's size fits its facts"
        );
        Self {
            size: size as u16,
            live: Live::Handle,
            release: Release::Block(release),
        }
    }

    /// The facts of an owned block of `size` bytes that is the value itself, with no handle: live
    /// while any byte is set, let go of by `release`, given the whole block, or by nothing when
    /// the value holds nothing to let go of. A value type's own family builds its facts (`sync`,
    /// the slices and strings of `bytes`); the value types of `connectivity` read theirs in one
    /// body of their own, and the test's.
    pub(crate) const fn of_bytes(
        size: usize,
        release: Option<unsafe fn(*mut u8) -> crate::result::ZResult>,
    ) -> Self {
        assert!(size > 0, "an owned block has bytes");
        assert!(
            size <= u16::MAX as usize,
            "an owned block's size fits its facts"
        );
        Self {
            size: size as u16,
            live: Live::Bytes,
            release: match release {
                Some(release) => Release::Block(release),
                None => Release::None,
            },
        }
    }

    /// Whether the facts name what lets go of a live block: a type whose drop retracts something.
    #[cfg(test)]
    pub(crate) fn releases(&self) -> bool {
        !matches!(self.release, Release::None)
    }

    /// The bytes of the owned block.
    #[cfg(test)]
    pub(crate) fn size(&self) -> usize {
        usize::from(self.size)
    }
}

// Each door below is in line, and hands the facts' fields to its out-of-line body: the export is
// then its type's constants and a jump, and the body is one copy for every type. The constants
// come last, so an export's own arguments stay in the registers they arrived in.

/// Zero the owned block at `obj` (pico `z_internal_*_null`); a null pointer is left alone.
///
/// # Safety
/// `obj` is null or points at an owned block of the type `facts` describes.
#[inline(always)]
pub(crate) unsafe fn obj_null(obj: *mut u8, facts: TypeFacts) {
    null_block(obj, usize::from(facts.size));
}

/// [`obj_null`]'s body.
///
/// # Safety
/// As [`obj_null`]'s, for a block of `size` bytes.
#[inline(never)]
pub(crate) unsafe fn null_block(obj: *mut u8, size: usize) {
    if !obj.is_null() {
        core::ptr::write_bytes(obj, 0, size);
    }
}

/// Whether the owned block at `obj` holds a live handle (pico `z_internal_*_check`). It reads one
/// word, the handle every owned block leads with, so it is the same for every type and needs no
/// facts, and no guard: nothing in it can panic.
///
/// # Safety
/// `obj` is null or points at an owned block.
#[inline(never)]
pub(crate) unsafe fn obj_check(obj: *const u8) -> bool {
    !obj.is_null() && !obj.cast::<Handle>().read().is_null()
}

/// Move the owned block at `src` into `dst` and leave `src` null (pico `z_*_take`); either pointer
/// null takes nothing.
///
/// # Safety
/// Each pointer is null or points at an owned block of the type `facts` describes.
#[inline(always)]
pub(crate) unsafe fn obj_move(dst: *mut u8, src: *mut u8, facts: TypeFacts) {
    move_block(dst, src, usize::from(facts.size));
}

/// [`obj_move`]'s body.
///
/// # Safety
/// As [`obj_move`]'s, for blocks of `size` bytes.
#[inline(never)]
unsafe fn move_block(dst: *mut u8, src: *mut u8, size: usize) {
    take_block(dst, src, size);
}

/// Drop the owned block at `obj` (pico `z_*_drop`): what its handle holds is let go with the
/// type's `drop`, and the block is left null. Idempotent on a null pointer or a null handle. An
/// entity's drop is its undeclaration ([`obj_retire`]) with the answer not returned.
///
/// # Safety
/// `obj` is null or points at an owned block of the type `facts` describes, whose handle is null
/// or one its `drop` takes.
#[inline(always)]
pub(crate) unsafe fn obj_drop(obj: *mut u8, facts: TypeFacts) {
    let _ = obj_retire(obj, crate::result::Z_OK, facts);
}

/// Let go of the owned block at `obj` as [`obj_drop`] does, answering what was found there, the
/// code of a door that undeclares an entity (pico `z_undeclare_*`, `retire_doors` of the core): a null
/// pointer or a gravestone, the null block a drop, a move or an undeclaration leaves, is `vacant`,
/// the code the door's zenoh-pico body answers for a value that names no session; a live block is
/// the release's answer. The rule's body ([`retire_with`]), out of line once for every type.
///
/// # Safety
/// As [`obj_drop`]'s.
#[inline(always)]
pub(crate) unsafe fn obj_retire(
    obj: *mut u8,
    vacant: crate::result::ZResult,
    facts: TypeFacts,
) -> crate::result::ZResult {
    retire_block(
        obj,
        vacant,
        usize::from(facts.size),
        facts.live,
        facts.release,
    )
}

/// [`obj_retire`]'s body.
///
/// # Safety
/// As [`obj_retire`]'s, for a block of `size` bytes that `live` reads and `release` lets go of.
#[inline(never)]
unsafe fn retire_block(
    obj: *mut u8,
    vacant: crate::result::ZResult,
    size: usize,
    live: Live,
    release: Release,
) -> crate::result::ZResult {
    retire_with(obj, vacant, size, live, |obj| release.run(obj))
}

/// Drop the owned block at `obj` as [`obj_drop`] does, with the rule's body in line: for a type
/// all of whose values are let go of at one place (bytes, an encoding), whose release is then
/// compiled into it instead of called through a pointer.
///
/// # Safety
/// As [`obj_drop`]'s.
#[inline(always)]
pub(crate) unsafe fn obj_drop_in_line(obj: *mut u8, facts: TypeFacts) {
    let _ = retire_with(
        obj,
        crate::result::Z_OK,
        usize::from(facts.size),
        facts.live,
        |obj| facts.release.run(obj),
    );
}

/// The rule every owned type's drop follows, its one body: a null pointer or a gravestone (a block
/// `live` does not read as live) is `vacant` and lets nothing go; a live block is let go of once
/// by `release`, whose answer it is, and left a gravestone, every byte zero, after the release has
/// run, as zenoh-pico clears an entity and then its value. Guarded, because the value's `Drop`
/// runs here.
///
/// # Safety
/// `obj` is null or points at an owned block of `size` bytes that `live` reads, whose live value
/// `release` lets go of.
#[inline(always)]
pub(crate) unsafe fn retire_with(
    obj: *mut u8,
    vacant: crate::result::ZResult,
    size: usize,
    live: Live,
    release: impl FnOnce(*mut u8) -> crate::result::ZResult,
) -> crate::result::ZResult {
    crate::ffi::guard_val(|| {
        if obj.is_null() {
            return vacant;
        }
        let holds = match live {
            Live::Handle => !obj.cast::<Handle>().read().is_null(),
            Live::Bytes => core::slice::from_raw_parts(obj, size)
                .iter()
                .any(|&byte| byte != 0),
            #[cfg(feature = "connectivity")]
            Live::Parts => true,
        };
        if !holds {
            return vacant;
        }
        #[cfg(test)]
        if crate::abi::counted_instead(|| match live {
            Live::Handle | Live::Bytes => true,
            #[cfg(feature = "connectivity")]
            Live::Parts => core::slice::from_raw_parts(obj, size)
                .iter()
                .any(|&byte| byte != 0),
        }) {
            core::ptr::write_bytes(obj, 0, size);
            return crate::result::Z_OK;
        }
        let found = release(obj);
        core::ptr::write_bytes(obj, 0, size);
        found
    })
}

/// Move the `size`-byte owned block at `src` into `dst` and leave `src` null. Either pointer
/// null takes nothing. The body of [`obj_move`], and of the doors that move a block whose loaned
/// form shares its layout (`z_bytes_take_from_loaned`).
///
/// # Safety
/// Each pointer is null or points at an owned block of `size` bytes whose null value is all zero
/// bits.
#[inline]
pub(crate) unsafe fn take_block(dst: *mut u8, src: *mut u8, size: usize) {
    if dst.is_null() || src.is_null() {
        return;
    }
    core::ptr::copy(src, dst, size);
    core::ptr::write_bytes(src, 0, size);
}

/// `facts()` on an owned type: its [`TypeFacts`], a constant, `$drop` its `drop`. Every family
/// emits it, and a family written out by hand (a loan that is not a reinterpretation, a drop of its
/// own) names it so that its null, take and drop are the shared bodies too.
macro_rules! impl_type_facts {
    ($Owned:ty, bytes $release:path) => {
        impl $Owned {
            /// The facts of this type the families' shared bodies read: a value in the block's own
            /// bytes, live while any of them is set.
            #[inline(always)]
            pub(crate) const fn facts() -> $crate::abi::TypeFacts {
                const FACTS: $crate::abi::TypeFacts = $crate::abi::TypeFacts::of_bytes(
                    ::core::mem::size_of::<$Owned>(),
                    ::core::option::Option::Some($release),
                );
                FACTS
            }
        }
        $crate::abi::owned_row!(facts $Owned);
    };
    ($Owned:ty, block $release:path) => {
        impl $Owned {
            /// The facts of this type the families' shared bodies read: a handle the whole block
            /// holds.
            #[inline(always)]
            pub(crate) const fn facts() -> $crate::abi::TypeFacts {
                const FACTS: $crate::abi::TypeFacts =
                    $crate::abi::TypeFacts::of_block(::core::mem::size_of::<$Owned>(), $release);
                FACTS
            }
        }
        $crate::abi::owned_row!(facts $Owned);
    };
    ($Owned:ty, entity) => {
        impl $Owned {
            /// The facts of this type the families' shared bodies read: an entity's handle.
            #[inline(always)]
            pub(crate) const fn facts() -> $crate::abi::TypeFacts {
                const FACTS: $crate::abi::TypeFacts =
                    $crate::abi::TypeFacts::of_entity(::core::mem::size_of::<$Owned>());
                FACTS
            }
        }
        $crate::abi::owned_row!(facts $Owned);
    };
    ($Owned:ty, $drop:expr) => {
        impl $Owned {
            /// The facts of this type the families' shared bodies read.
            #[inline(always)]
            pub(crate) const fn facts() -> $crate::abi::TypeFacts {
                const FACTS: $crate::abi::TypeFacts =
                    $crate::abi::TypeFacts::of(::core::mem::size_of::<$Owned>(), $drop);
                FACTS
            }
        }
        $crate::abi::owned_row!(facts $Owned);
    };
}

pub(crate) use impl_type_facts;
