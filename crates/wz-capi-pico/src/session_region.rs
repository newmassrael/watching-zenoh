// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's arena over memory the program hands over (`zext.h`, the session region doors).
//!
//! A config may name a region of the program's memory (`zext_config_set_session_region`); the session
//! opened from it reserves its one arena there in place of the build's memory (the system's pages
//! on a host, the heap on an image). While an open or a session holds a region, the library's record
//! of it lies in the region's head ([`RegionHead`]) and is linked to the records of the other regions
//! held ([`HELD`]), so the records need no memory of the library's but the first one's address. What a
//! region holds before it is taken is never read: whether a region is held is asked of the list, and
//! a program may hand over memory with anything in it.
//!
//! A region starts at any address: its head lies at the first address on the record's alignment from
//! there, and what the alignment skips is neither read nor written.
//!
//! The region is the session's from its open until its arena is given back, when the session and
//! every entity of it are dropped. One open at a time holds a byte: an open over a region that
//! shares one with a region held is refused, wherever the two start.
//! An open whose arena does not fit is refused with `Z_EINVAL`, having bound and dialled nothing.
//! A program asks what a config's session takes before it (`zext_config_get_session_region_size`).

use core::alloc::Layout;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ptr::NonNull;

use wz_platform::sync::ThreadsLock;

use crate::abi::z_loaned_config_t;
use crate::config::stating;
use crate::ffi::{guarded, size_into};
use crate::lent::Lent;
use crate::open_measure::measured;
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};
use crate::sized::Out;

/// What a region's record takes of it, and the alignment it lies on.
const HEAD: Layout = Layout::new::<RegionHead>();

/// The bytes a region's head may take of it, wherever it starts.
const HEAD_ANYWHERE_BYTES: usize = Lent::told(HEAD);

/// The bytes of a region that holds `block` after its head wherever it starts, and the alignment the
/// library lays the two on in it: what [`RegionHead`] asks of a region. `None` past the address space.
pub(crate) const fn region_for(block: Layout) -> Option<(usize, usize)> {
    match headed(block) {
        Some(whole) => Some((Lent::told(whole), whole.align())),
        None => None,
    }
}

/// A region's head with `block` after it, from an address on the stricter of their alignments.
/// `None` past the address space.
const fn headed(block: Layout) -> Option<Layout> {
    let align = if block.align() > HEAD.align() {
        block.align()
    } else {
        HEAD.align()
    };
    let Some(bytes) = HEAD.size().checked_add(block.size()) else {
        return None;
    };
    match Layout::from_size_align(bytes, align) {
        Ok(whole) => Some(whole),
        Err(_) => None,
    }
}

/// What the library keeps of a region an open or a session holds.
struct Held {
    /// The next region of [`HELD`].
    next: Option<&'static RegionHead>,
    /// The region's first address, by the program's own pointer, which reaches the whole region: the
    /// arena's block is lent from it.
    base: NonNull<c_void>,
    /// The bytes of the region, the head among them, as the open that holds it stated them.
    len: usize,
    /// What the open asked last of the region, the head among its bytes, fit or not; 0 before it.
    asked: usize,
    /// What a session's arena takes of the region, the head among its bytes, from its reserve until
    /// it is given back; 0 for none.
    arena: usize,
    /// The open that took the region is under way.
    opening: bool,
}

impl Held {
    /// Whether the region shares a byte with the `len` bytes at `base`.
    fn meets(&self, base: *const c_void, len: usize) -> bool {
        let (ours, theirs) = (self.base.as_ptr() as usize, base as usize);
        ours < theirs.saturating_add(len) && theirs < ours.saturating_add(self.len)
    }

    /// What is held of the region now: an open under way holds the record alone until its arena
    /// lies there.
    fn bytes(&self) -> usize {
        self.arena.max(HEAD_ANYWHERE_BYTES)
    }
}

/// The library's record of a region, in its head from the open that takes the region until both that
/// open has ended and the session's arena is given back. Reached under [`HELD`]'s lock alone.
#[repr(transparent)]
pub(crate) struct RegionHead(UnsafeCell<Held>);

// SAFETY: what the cell holds is read and written under `HELD`'s lock alone.
unsafe impl Sync for RegionHead {}

/// The regions held, each by its record in its own head: the first of them.
struct HeldRegions(Option<&'static RegionHead>);

/// Every region an open or a session of the process holds. The program's own threads reach it beside
/// the library's calls (`zext_session_region_get_state` names no session), so its lock keeps threads
/// out in a build of one thread too.
static HELD: ThreadsLock<HeldRegions> = ThreadsLock::new(HeldRegions(None));

impl HeldRegions {
    /// The first region held that `is` says yes of, and what `of` reads of it.
    fn find<R>(&self, is: impl Fn(&Held) -> bool, of: impl FnOnce(&Held) -> R) -> Option<R> {
        let mut at = self.0;
        while let Some(head) = at {
            // SAFETY: under the list's lock, which a borrow of the list is.
            let held = unsafe { &*head.0.get() };
            if is(held) {
                return Some(of(held));
            }
            at = held.next;
        }
        None
    }

    /// Take `gone`, a region of the list, out of it.
    fn unlink(&mut self, gone: &RegionHead) {
        let mut at = &mut self.0;
        while let Some(head) = *at {
            // SAFETY: under the list's lock, which a borrow of the list is; each record is borrowed once,
            // as the walk comes to it.
            let next = unsafe { &mut (*head.0.get()).next };
            if core::ptr::eq(head, gone) {
                *at = *next;
                return;
            }
            at = next;
        }
    }
}

impl RegionHead {
    /// Read or change the record, and let the region go once nothing holds it: from then on it is the
    /// program's, and its record is not reached again.
    fn with<R>(&self, change: impl FnOnce(&mut Held) -> R) -> R {
        HELD.with(|regions| {
            let (answer, free) = {
                // SAFETY: under the lock; the borrow ends before the list is walked.
                let held = unsafe { &mut *self.0.get() };
                let answer = change(held);
                (answer, !held.opening && held.arena == 0)
            };
            if free {
                regions.unlink(self);
            }
            answer
        })
    }
}

impl wz_capi_coop::arena::ArenaMemory for RegionHead {
    /// The bytes after the head, aligned as `layout` asks, when the region would hold them wherever
    /// it started and no arena lies there. Asked by the open that holds the region.
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
        let whole = headed(layout)?;
        let asked = Lent::told(whole);
        self.with(|held| {
            held.asked = asked;
            if asked > held.len || held.arena != 0 {
                return None;
            }
            let head = Lent::on(HEAD.align(), held.base.as_ptr())?;
            // The region's `asked` bytes hold `whole` from any address on, and so `layout` from the
            // first address past the head on its alignment: memory the program handed over until the
            // arena is given back.
            let past = head.as_ptr().wrapping_add(HEAD.size());
            let block = Lent::on(whole.align(), past.cast())?;
            held.arena = asked;
            Some(block)
        })
    }

    // The region is the program's again once the session and every entity of it are dropped.
    wz_capi_coop::goes_back_at_the_drop! {
        fn goes_back_at_the_drop(&self) -> bool {
            true
        }
    }

    unsafe fn release(&self, _base: NonNull<u8>, _layout: Layout) {
        self.with(|held| held.arena = 0);
    }
}

/// An open's hold on a region, from its claim until the open ends: then the region is held by the
/// session's arena where one lies there, and free otherwise.
pub(crate) struct RegionClaim {
    head: &'static RegionHead,
}

impl Drop for RegionClaim {
    fn drop(&mut self) {
        self.head.with(|held| held.opening = false);
    }
}

impl RegionClaim {
    /// The code of an open refused for want of the region's bytes, told with how many it lacks;
    /// `None` for one the region did not refuse. Out of line, as the open that asks lies under the
    /// engine's prepare.
    #[cold]
    #[inline(never)]
    pub(crate) fn short(&self) -> Option<ZResult> {
        let (asked, len) = self.head.with(|held| (held.asked, held.len));
        (asked > len).then(|| crate::ffi::short_storage(asked, len))
    }
}

/// The code of an open over a region another open or a session holds: the program's to wait for, and
/// no memory of the library's.
pub(crate) fn region_held() -> ZResult {
    #[cfg(feature = "call-cause")]
    crate::call_cause::because(
        Z_EINVAL,
        crate::call_cause::Why::of(wz_session_core::link::LinkCauseKind::WrongState),
    );
    Z_EINVAL
}

/// A region a config names (`zext_config_set_session_region`), long enough for a head wherever it
/// starts.
#[derive(Clone, Copy)]
pub(crate) struct SessionRegion {
    base: NonNull<c_void>,
    len: usize,
}

// SAFETY: the region is the program's memory handed to the library (`zext_config_set_session_region`),
// reached by the one open that claims it.
unsafe impl Send for SessionRegion {}
// SAFETY: as for `Send`: a shared region is an address and a length.
unsafe impl Sync for SessionRegion {}

impl SessionRegion {
    /// Take the region for one open: `None` while another open or a session holds a byte of it.
    fn hold(self) -> Option<RegionClaim> {
        let head = Lent::on(HEAD.align(), self.base.as_ptr())?.cast::<RegionHead>();
        HELD.with(|regions| {
            let met = regions.find(|held| held.meets(self.base.as_ptr(), self.len), |_| ());
            if met.is_some() {
                return None;
            }
            let record = RegionHead(UnsafeCell::new(Held {
                next: regions.0,
                base: self.base,
                len: self.len,
                asked: 0,
                arena: 0,
                opening: true,
            }));
            // SAFETY: the config door's caller left the region to the library, which holds none of its
            // bytes yet; the region holds a head wherever it starts, and this one is on its alignment.
            let head = unsafe {
                head.write(record);
                head.as_ref()
            };
            regions.0 = Some(head);
            Some(RegionClaim { head })
        })
    }

    /// The memory the open's arena is reserved from, the region taken for that open: `None`
    /// while another open or a session holds a byte of it.
    pub(crate) fn claim(self) -> Option<(wz_capi_coop::arena::AnyMemory, RegionClaim)> {
        let claim = self.hold()?;
        Some((wz_capi_coop::arena::AnyMemory::of(claim.head), claim))
    }
}

/// The session opened from `config` reserves its arena in the `len` bytes at `base`, any address,
/// after the library's record of the region; what the bytes hold is not read. A second call replaces
/// the first. `Z_OK`; `Z_ERR_NULL` for a NULL config or base; `Z_EINVAL` for a `len` the record may
/// fill; `ZEXT_ERR_UNSUPPORTED` on the tokio engine, whose session lies in no arena.
///
/// # Safety
/// `config` is null or a loaned config. `base` is null or the start of `len` writable bytes the
/// program leaves to the library while an open from the config, or its session, holds them.
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_session_region(
    config: *mut z_loaned_config_t,
    base: *mut c_void,
    len: usize,
) -> ZResult {
    stating(config, |state| {
        let base = NonNull::new(base).ok_or(Z_ERR_NULL)?;
        if len <= HEAD_ANYWHERE_BYTES {
            return Err(crate::ffi::short_storage(HEAD_ANYWHERE_BYTES + 1, len));
        }
        state.region = Some(SessionRegion { base, len });
        Ok(())
    })
}

/// The bytes of a region that holds the session `z_open` opens from `config`, wherever the region
/// starts, the head among them, in `out` (rule E4), 0 on every refusal. `config` is read as `z_open`
/// reads it and left as it was, and nothing is opened, bound, joined or dialled. `Z_OK`; `Z_ERR_NULL`
/// for a NULL argument; the code `z_open` refuses `config` with before it takes the memory of a session,
/// what the process pools hold apart; `Z_ERR_SYSTEM_OUT_OF_MEMORY` for a size past what an object may
/// take.
///
/// # Safety
/// `config` is null or a live loaned config nothing changes during the call; `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_config_get_session_region_size(
    config: *const z_loaned_config_t,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        let _told = crate::ffi::HandsOn;
        // SAFETY: the caller's.
        let block = unsafe { measured(config) }.and_then(|(measure, code)| measure.block(code));
        let bytes = block.map(|block| region_for(block).map(|(bytes, _)| bytes));
        // SAFETY: the caller's.
        unsafe { size_into(out, bytes) }
    })
}

/// What is held of the region at `base`, as `zext_session_region_get_state` reports it, into
/// a struct the program sized (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct zext_session_region_state_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// What an open under way or a session holds of the region now, the library's record among its
    /// bytes; 0 when the region is the program's.
    pub held_bytes: usize,
}

// SAFETY: `#[repr(C)]` with `struct_size` first.
crate::sized::sized_out!(unsafe zext_session_region_state_t);

/// What is held of the region `base` lies in, in `out`; memory no open and no session holds is the
/// program's, and nothing is held of it, whatever lies there. `Z_OK`; `Z_ERR_NULL` for a NULL
/// argument; `Z_EINVAL` for a `struct_size` short of the base. A refusal writes nothing.
///
/// # Safety
/// `base` is any address, never read; `out` is null or a struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_session_region_get_state(
    base: *const c_void,
    out: *mut zext_session_region_state_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        if base.is_null() {
            return Z_ERR_NULL;
        }
        let held = HELD.with(|regions| regions.find(|held| held.meets(base, 1), Held::bytes));
        out.put(&zext_session_region_state_t {
            struct_size: 0,
            held_bytes: held.unwrap_or(0),
        });
        Z_OK
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A region of the program's from an address on 16.
    #[repr(C, align(16))]
    struct Region([u8; 1024]);

    fn region() -> &'static mut Region {
        alloc::boxed::Box::leak(alloc::boxed::Box::new(Region([0; 1024])))
    }

    /// What a program's memory holds before the library is handed it.
    const LEFT: u8 = 0xA5;

    /// The `len` bytes from `from` of a region of its own that holds [`LEFT`] throughout.
    fn filled(from: usize, len: usize) -> SessionRegion {
        let memory = core::ptr::from_mut(region()).cast::<u8>();
        // SAFETY: a leaked region of the test's.
        unsafe { memory.write_bytes(LEFT, size_of::<Region>()) };
        SessionRegion {
            base: NonNull::new(memory.wrapping_add(from).cast()).expect("a region"),
            len,
        }
    }

    /// The bytes of `region`, read one by one through the pointer the library was handed.
    fn bytes(region: SessionRegion, at: core::ops::Range<usize>) -> impl Iterator<Item = u8> {
        let base = region.base.as_ptr().cast::<u8>();
        // SAFETY: `at` lies in the test's region, which no other thread reaches.
        at.map(move |at| unsafe { base.add(at).read() })
    }

    /// What is held of the region `at` bytes into `region`.
    fn held(region: SessionRegion, at: usize) -> usize {
        let base = region.base.as_ptr().cast::<u8>().wrapping_add(at);
        state(base.cast()).expect("an address").held_bytes
    }

    fn state(base: *const c_void) -> Result<zext_session_region_state_t, ZResult> {
        let mut out = zext_session_region_state_t {
            struct_size: size_of::<zext_session_region_state_t>(),
            ..Default::default()
        };
        // SAFETY: `base` is a live region or the case the door refuses; `out` is live.
        match unsafe { zext_session_region_get_state(base, &mut out) } {
            Z_OK => Ok(out),
            code => Err(code),
        }
    }

    /// Memory no session holds is the program's whatever lies in it, and the state door refuses a
    /// NULL argument and a short struct. Turned red by a door that reads the memory it is asked of.
    #[test]
    fn nothing_is_held_of_memory_the_library_was_never_handed() {
        let region = filled(0, size_of::<Region>());
        let base = region.base.as_ptr().cast_const();
        assert_eq!(
            state(base),
            Ok(zext_session_region_state_t {
                struct_size: size_of::<zext_session_region_state_t>(),
                held_bytes: 0,
            })
        );
        assert_eq!(state(core::ptr::null()), Err(Z_ERR_NULL));
        // SAFETY: null is the case the door refuses.
        assert_eq!(
            unsafe { zext_session_region_get_state(base, core::ptr::null_mut()) },
            Z_ERR_NULL
        );
        crate::sized::a_short_struct_is_refused_untouched::<zext_session_region_state_t, _>(
            // SAFETY: `out` is a live struct of this build's size.
            |out| unsafe { zext_session_region_get_state(base, out) },
            Z_EINVAL,
        );
    }

    /// The size of a region is refused for a NULL argument and with the code the open refuses the config
    /// with, the size 0. Turned red by a size told of a config no session opens from, or one left as
    /// it was by a refusal.
    #[test]
    fn the_size_of_a_region_is_refused_where_the_open_is() {
        let size = |config: *const z_loaned_config_t| {
            let mut bytes = 1;
            // SAFETY: `config` is null or a live local, `bytes` a live local.
            let code = unsafe { zext_config_get_session_region_size(config, &mut bytes) };
            (code, bytes)
        };
        assert_eq!(size(core::ptr::null()), (Z_ERR_NULL, 0));
        let mut cfg = crate::config::ConfigState::default();
        assert_eq!(cfg.insert(crate::Z_CONFIG_MODE_KEY, "neither"), Z_OK);
        let config = z_loaned_config_t {
            handle: core::ptr::from_ref(&cfg).cast_mut().cast(),
            _pad: [core::ptr::null_mut(); 3],
        };
        // SAFETY: null is the case the door refuses, and the config is a live local.
        let nowhere =
            unsafe { zext_config_get_session_region_size(&config, core::ptr::null_mut()) };
        assert_eq!(nowhere, Z_ERR_NULL);
        let mut stated = crate::config_limits::Stated::OPENING;
        let open = crate::session::open_config(&cfg);
        let mut endpoints = crate::session::ReadEndpoints::unread();
        let refused = crate::session::read_open(&cfg, &open, &mut endpoints, stated.at())
            .err()
            .map(crate::session::OpenRefused::code)
            .expect("CONTROL: the open refuses the mode");
        assert_eq!(size(&config), (refused, 0));
    }

    /// The config door refuses a NULL config or base and a length a head may fill, and takes any other
    /// memory, whatever lies in it, which it neither writes nor holds: that is the open's. Turned red by
    /// a door that asks the memory to be zero, or writes a record before an open.
    #[test]
    fn the_config_door_takes_memory_with_anything_in_it() {
        let mut cfg: crate::abi::z_owned_config_t = unsafe { core::mem::zeroed() };
        let region = filled(0, size_of::<Region>());
        let base = region.base.as_ptr();
        // SAFETY: each pointer is live or the null case the door refuses.
        unsafe {
            assert_eq!(crate::z_config_default(&mut cfg), Z_OK);
            let config = crate::z_config_loan_mut(&mut cfg);
            for (config, base, len, answer) in [
                (core::ptr::null_mut(), base, region.len, Z_ERR_NULL),
                (config, core::ptr::null_mut(), region.len, Z_ERR_NULL),
                (config, base, HEAD_ANYWHERE_BYTES, Z_EINVAL),
                (config, base, HEAD_ANYWHERE_BYTES + 1, Z_OK),
                (config, base, region.len, Z_OK),
            ] {
                assert_eq!(
                    zext_config_set_session_region(config, base, len),
                    answer,
                    "{len} bytes"
                );
            }
            crate::z_config_drop(crate::z_config_move(&mut cfg));
        }
        assert!(bytes(region, 0..region.len).all(|byte| byte == LEFT));
        assert_eq!(held(region, 0), 0);
    }

    /// A region starts at any address with anything in it, and an arena asks the same of it from every
    /// one, lies in what it asked and is refused a byte less; the bytes before the head are left as they
    /// were. Turned red by a head laid where the region starts, or bytes asked that hang on the address.
    #[test]
    fn a_region_holds_what_an_arena_asks_wherever_it_starts() {
        use wz_capi_coop::arena::ArenaMemory;
        let arena = Layout::from_size_align(256, 64).expect("a layout");
        let asked = Lent::told(headed(arena).expect("a layout"));
        for from in 0..16 {
            for (len, fits) in [(asked - 1, false), (asked, true)] {
                let region = filled(from, len);
                let start = region.base.as_ptr() as usize;
                let skipped = start.next_multiple_of(HEAD.align()) - start;
                let claim = region.hold().expect("memory nothing holds");
                assert_eq!(
                    held(region, 0),
                    HEAD_ANYWHERE_BYTES,
                    "the open's, from {from}"
                );
                let block = claim.head.reserve(arena);
                assert_eq!(block.is_some(), fits, "{len} bytes from {from}");
                assert_eq!(claim.short().is_none(), fits, "{len} bytes from {from}");
                if let Some(block) = block {
                    assert_eq!(held(region, 0), asked, "from {from}");
                    assert_eq!(claim.head.reserve(arena), None, "one arena in a region");
                    let at = block.as_ptr() as usize - start;
                    assert!((start + at).is_multiple_of(64));
                    assert!(at >= skipped + HEAD.size() && at + 256 <= asked);
                    // SAFETY: the block the reserve gave, given back once.
                    unsafe { claim.head.release(block, arena) };
                }
                drop(claim);
                assert_eq!(held(region, 0), 0, "from {from}");
                assert!(bytes(region, 0..skipped).all(|byte| byte == LEFT));
            }
        }
    }

    /// One open at a time claims a region, which is free again only once both the open has ended and
    /// the arena is given back, in either order. Turned red by an open's end that frees a region
    /// whose arena still lies there.
    #[test]
    fn a_region_holds_one_arena_and_is_free_once_open_and_arena_end() {
        use wz_capi_coop::arena::ArenaMemory;
        let region = filled(0, size_of::<Region>());
        let fits = Layout::from_size_align(256, 16).expect("a layout");

        // The open ends first: the arena still lies there.
        let claim = region.hold().expect("a free region");
        assert!(region.hold().is_none(), "one open at a time");
        let head = claim.head;
        let block = head.reserve(fits).expect("it fits past the head");
        drop(claim);
        assert!(region.hold().is_none(), "the arena holds it");
        assert!(held(region, 0) > 256);
        // SAFETY: the block the reserve gave, given back once.
        unsafe { head.release(block, fits) };
        assert_eq!(held(region, 0), 0);

        // The arena goes first: the open still holds it until it ends.
        let claim = region.hold().expect("free again");
        let block = claim.head.reserve(fits).expect("it fits");
        // SAFETY: as above.
        unsafe { claim.head.release(block, fits) };
        assert!(region.hold().is_none(), "the open holds it");
        drop(claim);
        assert!(region.hold().is_some(), "free once both ended");
    }

    /// A region that shares a byte with one held is refused, wherever the two start, and one beside it
    /// is taken; every address in a region held answers that region, and none beside it does. Turned red
    /// by a region held by its first address alone.
    #[test]
    fn a_region_that_shares_a_byte_with_one_held_is_refused() {
        let whole = filled(0, size_of::<Region>());
        let part = |from: usize, len| SessionRegion {
            base: NonNull::new(whole.base.as_ptr().cast::<u8>().wrapping_add(from).cast())
                .expect("a region"),
            len,
        };
        let claim = part(256, 256).hold().expect("a free region");
        for (from, len, taken) in [
            (0, 1024, false),
            (0, 257, false),
            (300, 100, false),
            (511, 256, false),
            (0, 256, true),
            (512, 256, true),
        ] {
            let other = part(from, len);
            assert_eq!(other.hold().is_some(), taken, "{len} bytes from {from}");
        }
        for (at, holds) in [(255, false), (256, true), (511, true), (512, false)] {
            assert_eq!(held(whole, at) > 0, holds, "the byte {at}");
        }
        drop(claim);
        assert!(whole.hold().is_some(), "free once the open ended");
    }

    /// Each region held is let go of by itself, whichever was taken first. Turned red by a list that
    /// loses the regions behind the one that goes, or keeps it.
    #[test]
    fn a_region_let_go_leaves_the_others_held() {
        for first_to_go in 0..3 {
            let regions = [(); 3].map(|()| filled(0, size_of::<Region>()));
            let mut claims = regions.map(|region| region.hold());
            assert!(claims.iter().all(Option::is_some));
            for gone in [first_to_go, (first_to_go + 1) % 3, (first_to_go + 2) % 3] {
                claims[gone] = None;
                for (region, claim) in regions.iter().zip(&claims) {
                    assert_eq!(held(*region, 0) > 0, claim.is_some());
                }
            }
        }
    }
}
