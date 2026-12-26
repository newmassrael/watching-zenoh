// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the memory of one area of the library comes from (`zext_memory_provide`, `zext.h`): the
//! program's, a region it hands over or a pair of functions it names, in place of the library's
//! own.
//!
//! An area is a memory the library reserves blocks from as it reserves them from its own
//! ([`ArenaMemory`]), so what is laid in a block knows nothing of whose it is. What a program
//! provides is changed only while the area has no block out: a block goes back to what gave it,
//! which is then what the area still holds.
//!
//! A door wz has and zenoh-pico does not, so it is `zext_*` and part of the unstable surface.

use core::alloc::Layout;
use core::ffi::c_void;
use core::mem::size_of;
use core::ptr::NonNull;

use crate::lent::Lent;
use wz_capi_coop::arena::{AnyMemory, ArenaMemory};
#[cfg(feature = "commit-rows")]
use wz_heap::late_commit::CommitDoor;
use wz_platform::sync::ThreadsLock;

use crate::ffi::guarded;
use crate::result::{ZResult, Z_EINVAL, Z_OK};
use crate::sized_in::{read_in, SizedIn};

/// An area of the library's memory, a `ZEXT_MEMORY_*`.
pub type zext_memory_area_t = u8;

/// The process pools, which the objects a program holds outside a session lie in.
pub const ZEXT_MEMORY_OBJECT_POOLS: zext_memory_area_t = 0;
/// The TLS library's arena (`tls-mbedtls`).
pub const ZEXT_MEMORY_TLS: zext_memory_area_t = 1;
/// The sessions, each in one block.
pub const ZEXT_MEMORY_SESSION: zext_memory_area_t = 2;

/// The alignment of a region a program provides.
pub const ZEXT_MEMORY_ALIGN: usize = 16;

/// Gives `bytes` bytes aligned to `align`, a power of two, or null when there are none.
pub type zext_memory_reserve_fn =
    unsafe extern "C" fn(bytes: usize, align: usize, context: *mut c_void) -> *mut c_void;

/// Takes back the `bytes` bytes at `base` that a [`zext_memory_reserve_fn`] gave.
pub type zext_memory_release_fn =
    unsafe extern "C" fn(base: *mut c_void, bytes: usize, context: *mut c_void);

/// The memory a program provides for an area, sized by the program (`crate::sized_in`): a region
/// (`base` and `len`, the other members zero) or a pair of functions (`reserve`, `release` and
/// `context`, `base` and `len` zero).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_memory_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The region's first byte, on [`ZEXT_MEMORY_ALIGN`]; null for functions.
    pub base: *mut c_void,
    /// The region's bytes.
    pub len: usize,
    /// Gives a block; null for a region.
    pub reserve: Option<zext_memory_reserve_fn>,
    /// Takes a block back; null leaves it with the library.
    pub release: Option<zext_memory_release_fn>,
    /// Handed to both functions, last.
    pub context: *mut c_void,
}

// SAFETY: `#[repr(C)]` with `struct_size` first; every other field zero is its absent value.
unsafe impl SizedIn for zext_memory_t {
    const BASE: usize = size_of::<Self>();
}

/// What a program provided for an area.
#[derive(Clone, Copy)]
enum Provided {
    /// The `len` bytes at `base`, one block at a time.
    Region { base: NonNull<u8>, len: usize },
    /// A block for each the area asks.
    Functions {
        reserve: zext_memory_reserve_fn,
        release: Option<zext_memory_release_fn>,
        context: *mut c_void,
    },
}

// SAFETY: the memory, the functions and their context are handed to the library to use from any
// thread (`zext_memory_provide`'s contract).
unsafe impl Send for Provided {}

impl Provided {
    /// What `memory` states, `None` for a null one; `Z_EINVAL` for one that states neither a
    /// region nor functions, both, or a region off its alignment or of no bytes.
    ///
    /// # Safety
    /// As [`zext_memory_provide`]'s.
    unsafe fn read(memory: *const zext_memory_t) -> Result<Option<Self>, ZResult> {
        if memory.is_null() {
            return Ok(None);
        }
        // SAFETY: the caller's.
        let stated = unsafe { read_in(memory) }?;
        // SAFETY: the caller's: a base that is not null starts `len` bytes the program hands over.
        let lent = unsafe { Lent::new(stated.base, stated.len) };
        match (lent, stated) {
            (
                Some(lent),
                zext_memory_t {
                    reserve: None,
                    release: None,
                    context,
                    ..
                },
            ) if context.is_null() && lent.fits(ZEXT_MEMORY_ALIGN, 1).is_ok() => {
                Ok(Some(Self::Region {
                    base: lent.span().cast(),
                    len: stated.len,
                }))
            }
            (
                None,
                zext_memory_t {
                    len: 0,
                    reserve: Some(reserve),
                    release,
                    context,
                    ..
                },
            ) => Ok(Some(Self::Functions {
                reserve,
                release,
                context,
            })),
            _ => Err(Z_EINVAL),
        }
    }

    /// A block of `layout`, or `None` when there is none; a block the program gives off its
    /// alignment is handed straight back.
    fn reserve(self, layout: Layout) -> Option<NonNull<u8>> {
        match self {
            Self::Region { base, len } => {
                // SAFETY: the region is the program's, handed over for the area, and has no other
                // block out ([`Area::reserve`]).
                let mut lent = unsafe { Lent::new(base.as_ptr().cast(), len) }?;
                lent.block(layout)
            }
            Self::Functions {
                reserve,
                release,
                context,
            } => {
                // SAFETY: the program's function, for its own context (`zext_memory_provide`).
                let given = unsafe { reserve(layout.size(), layout.align(), context) };
                let block = NonNull::new(given.cast::<u8>())?;
                if (given as usize).is_multiple_of(layout.align()) {
                    return Some(block);
                }
                if let Some(release) = release {
                    // SAFETY: as above, for the block just given.
                    unsafe { release(given, layout.size(), context) };
                }
                None
            }
        }
    }

    /// Give back the block of `layout` at `base`.
    ///
    /// # Safety
    /// [`Self::reserve`] gave `base` for `layout`, and nothing uses it after.
    unsafe fn release(self, base: NonNull<u8>, layout: Layout) {
        if let Self::Functions {
            release: Some(release),
            context,
            ..
        } = self
        {
            // SAFETY: the caller's, and the program's function for its own context.
            unsafe { release(base.as_ptr().cast(), layout.size(), context) };
        }
    }
}

/// One area's memory: what the program provided for it, or the library's own.
pub(crate) struct Area {
    own: AnyMemory,
    /// Kept from threads in a build of one thread too: the last commit of a place the program's
    /// stack was lent gives a session's block back here, on whichever thread makes it.
    held: ThreadsLock<Held>,
}

/// What an area holds.
struct Held {
    provided: Option<Provided>,
    /// The blocks out, one being asked for among them.
    blocks: usize,
}

impl Area {
    /// The area whose memory is `own` until a program provides for it.
    pub(crate) const fn over(own: AnyMemory) -> Self {
        Self {
            own,
            held: ThreadsLock::new(Held {
                provided: None,
                blocks: 0,
            }),
        }
    }

    /// Whether a program provides this area's memory.
    pub(crate) fn is_provided(&self) -> bool {
        self.held.with(|held| held.provided.is_some())
    }

    /// The area's next block comes from `provided`, or with `None` from the library's own memory;
    /// `false`, with nothing changed, while a block is out.
    fn provide(&self, provided: Option<Provided>) -> bool {
        self.held.with(|held| {
            let free = held.blocks == 0;
            if free {
                held.provided = provided;
            }
            free
        })
    }

    /// Count one block in.
    fn taken_back(&self) {
        self.held
            .with(|held| held.blocks = held.blocks.saturating_sub(1));
    }
}

impl Area {
    /// The area's next block, what `provide` gives of what a program provided or `own` of the
    /// library's own memory, counted out.
    fn take<B>(
        &self,
        provide: impl FnOnce(Provided) -> Option<B>,
        own: impl FnOnce(AnyMemory) -> Option<B>,
    ) -> Option<B> {
        // Counted before it is asked for, so nothing is provided meanwhile, and asked for with the
        // lock let go of: the program's function runs there.
        let provided = self.held.with(|held| {
            let one = matches!(held.provided, Some(Provided::Region { .. }));
            if one && held.blocks != 0 {
                return None;
            }
            held.blocks = held.blocks.checked_add(1)?;
            Some(held.provided)
        })?;
        let block = match provided {
            Some(provided) => provide(provided),
            None => own(self.own),
        };
        if block.is_none() {
            self.taken_back();
        }
        block
    }
}

impl ArenaMemory for Area {
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
        self.take(
            |provided| provided.reserve(layout),
            |own| own.reserve(layout),
        )
    }

    /// What a program provides is its own whole; the library's own memory commits its pages as it
    /// says itself.
    #[cfg(feature = "commit-rows")]
    fn reserve_late(&self, layout: Layout) -> Option<(NonNull<u8>, Option<CommitDoor>)> {
        self.take(
            |provided| provided.reserve(layout).map(|block| (block, None)),
            |own| own.reserve_late(layout),
        )
    }

    fn reserves_zeroed(&self) -> bool {
        !self.is_provided() && self.own.reserves_zeroed()
    }

    /// What a program provides is asked once for each session, for the bytes its config came to.
    #[cfg(wz_open_ahead)]
    fn takes_ahead(&self) -> bool {
        !self.is_provided() && self.own.takes_ahead()
    }

    /// A program that provides the memory holds every byte of a session in it, so each link's queue
    /// lies in the arena; else those past the first link's are the library's own memory's to give.
    #[cfg(feature = "app-transport")]
    fn link_queues(&self) -> Option<wz_session_core::app_link_table::AnyQueueMemory> {
        if self.is_provided() {
            return None;
        }
        self.own.link_queues()
    }

    // A program that provides the memory of its sessions is promised each block as its session drops
    // (`ZEXT_MEMORY_SESSION` in zext/memory.h).
    wz_capi_coop::goes_back_at_the_drop! {
        fn goes_back_at_the_drop(&self) -> bool {
            self.is_provided()
        }
    }

    unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
        // SAFETY: the caller's: this area gave the block, from what it still holds, which no
        // provide changes while the block is out.
        unsafe {
            match self.held.with(|held| held.provided) {
                Some(provided) => provided.release(base, layout),
                None => self.own.release(base, layout),
            }
        }
        self.taken_back();
    }
}

/// The process pools' memory.
pub(crate) static OBJECT_POOLS: Area = Area::over(crate::process_pool::REGION_MEMORY);

/// The memory of every session whose config names no region of its own
/// (`zext_config_set_session_region`).
pub(crate) static SESSION: Area = Area::over(crate::session::PRESET_MEMORY);

/// The memory the TLS library's arena is asked of, where a program provides functions for it.
#[cfg(feature = "tls-mbedtls")]
static TLS: Area = Area::over(AnyMemory::of(&wz_capi_coop::arena::AllocatorMemory));

/// The TLS library's arena comes from `provided`, or is the heap's block again; `false` once the
/// library has started on what it keeps.
#[cfg(feature = "tls-mbedtls")]
fn provide_tls(provided: Option<Provided>) -> bool {
    use wz_capi_coop::tls::{provide_arena, ArenaSource};

    let source = match provided {
        None => None,
        Some(Provided::Region { base, len }) => {
            let Some(len) = core::num::NonZeroUsize::new(len) else {
                return false;
            };
            Some(ArenaSource::Region { base, len })
        }
        Some(Provided::Functions { .. }) => Some(ArenaSource::Asked(AnyMemory::of(&TLS))),
    };
    // The functions before the arena that asks them, and taken away again where it takes none.
    if !TLS.provide(provided) {
        return false;
    }
    // SAFETY: a region is the program's, handed over as `zext_memory_provide` asks, which is what
    // the arena asks of one.
    let taken = unsafe { provide_arena(source) }.is_ok();
    if !taken {
        TLS.provide(None);
    }
    taken
}

/// Take the memory of `area` from what `memory` states, or with a null `memory` from the library
/// again. `Z_OK`; `Z_EINVAL` for an area no build has, a `memory` that states neither a region nor
/// functions, or both, a region off its alignment or of no bytes, a `struct_size` short of the
/// struct, and while the area holds memory of either; `ZEXT_ERR_UNSUPPORTED` for an area this build
/// has not, or a `memory` with a member it has not. A refusal changes nothing.
///
/// # Safety
/// `memory` is null or a struct of its `struct_size` readable bytes. A region it states is
/// writable, overlaps no other memory lent to the library and is left to the library until the area
/// is provided for anew; functions it states may be called from any thread until then, on their
/// context, call nothing of the library, and give a block of the bytes asked that is the library's
/// alone until it is released.
#[no_mangle]
pub unsafe extern "C" fn zext_memory_provide(
    area: zext_memory_area_t,
    memory: *const zext_memory_t,
) -> ZResult {
    guarded(|| {
        #[cfg(not(feature = "tls-mbedtls"))]
        if area == ZEXT_MEMORY_TLS {
            return crate::result::ZEXT_ERR_UNSUPPORTED;
        }
        let provide: fn(Option<Provided>) -> bool = match area {
            ZEXT_MEMORY_OBJECT_POOLS => |provided| OBJECT_POOLS.provide(provided),
            ZEXT_MEMORY_SESSION => |provided| SESSION.provide(provided),
            #[cfg(feature = "tls-mbedtls")]
            ZEXT_MEMORY_TLS => provide_tls,
            _ => return Z_EINVAL,
        };
        // SAFETY: the caller's.
        match unsafe { Provided::read(memory) } {
            Ok(provided) if provide(provided) => Z_OK,
            Ok(_) => Z_EINVAL,
            Err(code) => code,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::ZEXT_ERR_UNSUPPORTED;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// A memory of the library's, which counts the blocks it has out.
    struct Own(AtomicUsize);

    impl ArenaMemory for Own {
        fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            wz_capi_coop::arena::AllocatorMemory.reserve(layout)
        }

        fn reserves_zeroed(&self) -> bool {
            true
        }

        unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
            self.0.fetch_sub(1, Ordering::SeqCst);
            // SAFETY: the caller's contract, handed on to the allocator that reserved it.
            unsafe { wz_capi_coop::arena::AllocatorMemory.release(base, layout) }
        }
    }

    /// An area of a test's, and its own memory.
    fn area() -> (Area, &'static Own) {
        let own: &'static Own =
            alloc::boxed::Box::leak(alloc::boxed::Box::new(Own(AtomicUsize::new(0))));
        (Area::over(AnyMemory::of(own)), own)
    }

    fn layout(bytes: usize, align: usize) -> Layout {
        Layout::from_size_align(bytes, align).expect("a layout")
    }

    /// A region of the test's, aligned as one is provided.
    #[repr(align(64))]
    struct Memory {
        _bytes: [u8; 256],
    }

    fn region() -> (NonNull<u8>, usize) {
        let memory = alloc::boxed::Box::leak(alloc::boxed::Box::new(Memory { _bytes: [0; 256] }));
        (NonNull::from(memory).cast(), 256)
    }

    /// What a program's functions were called with, behind their context: the allocator's blocks
    /// out, and how far into one the block handed is.
    struct Called {
        out: AtomicUsize,
        bytes: AtomicUsize,
        off: usize,
    }

    unsafe extern "C" fn reserve(bytes: usize, align: usize, context: *mut c_void) -> *mut c_void {
        // SAFETY: the context is the test's, live while the functions are provided.
        let called = unsafe { &*context.cast::<Called>() };
        called.out.fetch_add(1, Ordering::SeqCst);
        called.bytes.store(bytes, Ordering::SeqCst);
        let taken = wz_capi_coop::arena::AllocatorMemory.reserve(layout(bytes + 64, align));
        let block = taken.expect("the allocator has room").as_ptr();
        block.wrapping_add(called.off).cast()
    }

    unsafe extern "C" fn release(base: *mut c_void, bytes: usize, context: *mut c_void) {
        // SAFETY: as `reserve`'s.
        let called = unsafe { &*context.cast::<Called>() };
        assert_eq!(bytes, called.bytes.load(Ordering::SeqCst), "whole");
        called.out.fetch_sub(1, Ordering::SeqCst);
        let block = base.cast::<u8>().wrapping_sub(called.off);
        let block = NonNull::new(block).expect("a block");
        // SAFETY: `reserve` took it of the allocator with this layout, given back once.
        unsafe { wz_capi_coop::arena::AllocatorMemory.release(block, layout(bytes + 64, 16)) };
    }

    fn functions(off: usize) -> (Provided, &'static Called) {
        let called: &'static Called = alloc::boxed::Box::leak(alloc::boxed::Box::new(Called {
            out: AtomicUsize::new(0),
            bytes: AtomicUsize::new(0),
            off,
        }));
        let provided = Provided::Functions {
            reserve,
            release: Some(release),
            context: core::ptr::from_ref(called).cast_mut().cast(),
        };
        (provided, called)
    }

    /// An area nothing is provided for reserves of the library's own memory, says of it what it
    /// says of itself, and gives its block back there.
    #[test]
    fn an_area_not_provided_for_is_the_librarys_own() {
        let (area, own) = area();
        assert!(!area.is_provided() && area.reserves_zeroed());
        let block = area.reserve(layout(32, 16)).expect("a block");
        assert_eq!(own.0.load(Ordering::SeqCst), 1);
        // SAFETY: the area gave the block for the layout, given back once.
        unsafe { area.release(block, layout(32, 16)) };
        assert_eq!(own.0.load(Ordering::SeqCst), 0);
    }

    /// A region gives one block at a time, inside it and on its alignment, none past its length,
    /// and again once the block is back; what the area is provided with changes only while none is
    /// out. Turned red by a region that gives two blocks over one another, or a provide that
    /// takes a region away from under its block.
    #[test]
    fn a_region_gives_one_block_at_a_time() {
        let (area, own) = area();
        let (base, len) = region();
        assert!(area.provide(Some(Provided::Region { base, len })));
        assert!(area.is_provided() && !area.reserves_zeroed());
        assert!(
            area.reserve(layout(len + 1, 16)).is_none(),
            "past its length"
        );
        let off = Provided::Region {
            // SAFETY: 16 bytes into 256.
            base: unsafe { base.add(16) },
            len: len - 16,
        };
        assert!(area.provide(Some(off)), "a refused block is none out");
        let block = area.reserve(layout(64, 64)).expect("it fits");
        assert_eq!(block.as_ptr() as usize, base.as_ptr() as usize + 64);
        assert!(area.reserve(layout(16, 16)).is_none(), "one at a time");
        assert!(!area.provide(None), "a block is out");
        // SAFETY: the area gave the block for the layout, given back once.
        unsafe { area.release(block, layout(64, 64)) };
        assert!(area.reserve(layout(len - 16, 16)).is_some(), "again");
        assert_eq!(own.0.load(Ordering::SeqCst), 0, "none of the library's");
    }

    /// A program's functions are asked for each block with the bytes and the context it named, and
    /// handed each back; a block off the alignment asked is handed back and not used. Turned red
    /// by a block returned to the library's memory, or a misaligned one laid over.
    #[test]
    fn a_programs_functions_give_and_take_every_block() {
        let (area, own) = area();
        let (provided, called) = functions(0);
        assert!(area.provide(Some(provided)));
        let first = area.reserve(layout(48, 16)).expect("a block");
        let second = area.reserve(layout(48, 16)).expect("another");
        assert_eq!(called.out.load(Ordering::SeqCst), 2);
        // SAFETY: the area gave each block for the layout, given back once.
        unsafe {
            area.release(first, layout(48, 16));
            area.release(second, layout(48, 16));
        }
        assert_eq!(called.out.load(Ordering::SeqCst), 0);

        let (crooked, called) = functions(8);
        assert!(area.provide(Some(crooked)), "none out");
        assert!(area.reserve(layout(48, 16)).is_none(), "off its alignment");
        assert_eq!(called.out.load(Ordering::SeqCst), 0, "handed back");
        assert!(area.provide(None), "none out");
        assert_eq!(own.0.load(Ordering::SeqCst), 0, "none of the library's");
    }

    /// What a program may state: nothing, a region or functions, and neither both, none, a region
    /// off its alignment or of no bytes, nor a region with a member of the functions'.
    #[test]
    fn a_stated_memory_is_a_region_or_functions() {
        let (base, len) = region();
        let none = zext_memory_t {
            struct_size: size_of::<zext_memory_t>(),
            base: core::ptr::null_mut(),
            len: 0,
            reserve: None,
            release: None,
            context: core::ptr::null_mut(),
        };
        let lent = zext_memory_t {
            base: base.as_ptr().cast(),
            len,
            ..none
        };
        let called = zext_memory_t {
            reserve: Some(reserve),
            ..none
        };
        // SAFETY: each struct is live, and what it states is only read here.
        let read = |memory: &zext_memory_t| unsafe { Provided::read(memory) };
        // SAFETY: a null memory states none.
        assert!(matches!(
            unsafe { Provided::read(core::ptr::null()) },
            Ok(None)
        ));
        assert!(matches!(read(&lent), Ok(Some(Provided::Region { .. }))));
        assert!(matches!(
            read(&called),
            Ok(Some(Provided::Functions { release: None, .. }))
        ));
        for refused in [
            none,
            zext_memory_t { len: 0, ..lent },
            zext_memory_t {
                base: lent.base.wrapping_byte_add(8),
                ..lent
            },
            zext_memory_t {
                reserve: Some(reserve),
                ..lent
            },
            zext_memory_t {
                release: Some(release),
                ..lent
            },
            zext_memory_t {
                context: lent.base,
                ..lent
            },
            zext_memory_t { len: 16, ..called },
        ] {
            assert!(matches!(read(&refused), Err(Z_EINVAL)));
        }
        crate::sized_in::the_size_rule_holds(&lent, Z_OK, |memory| {
            // SAFETY: the rule's struct is live for its `struct_size`.
            unsafe { Provided::read(memory) }.map_or_else(|code| code, |_| Z_OK)
        });
    }

    /// An area no build has is refused by its number, and the TLS library's in a build without it
    /// by name, whatever the memory.
    #[test]
    fn an_area_the_build_has_not_is_refused() {
        // SAFETY: a null memory is read by no area.
        let code = |area| unsafe { zext_memory_provide(area, core::ptr::null()) };
        assert_eq!(code(u8::MAX), Z_EINVAL);
        if cfg!(not(feature = "tls-mbedtls")) {
            assert_eq!(code(ZEXT_MEMORY_TLS), ZEXT_ERR_UNSUPPORTED);
        }
    }
}
