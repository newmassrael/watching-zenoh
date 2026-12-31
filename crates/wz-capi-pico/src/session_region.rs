// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's arena over memory the program hands over (`zext.h`, the session region doors).
//!
//! A config may name a region of the program's memory (`zext_config_set_session_region`); the session
//! opened from it reserves its one arena there in place of the build's memory (the system's pages
//! on a host, the heap on an image). The library keeps its record of the region in the region's
//! first [`ZEXT_SESSION_REGION_HEAD_BYTES`]: whether a session holds it, what the last open asked
//! of it and what a session's arena holds of it now. So the record is the region's own, needs no
//! memory of the library's, and a program reads it by the region's address
//! (`zext_session_region_get_state`).
//!
//! A region starts at any address: its head lies at the first address on
//! [`ZEXT_SESSION_REGION_ALIGN`] from there ([`head_from`]), the same whoever asks and whenever, so the
//! record is found again by the region's address alone and what the alignment skips is never read.
//!
//! The region is the session's from its open until its arena is given back, when the session and
//! every entity of it are dropped; one open at a time holds it, a second refused while it does.
//! An open whose arena does not fit is refused with `Z_EINVAL`, having bound and dialled nothing,
//! and the bytes it asked are left in the record. A program asks what a config's session takes before
//! it (`zext_config_get_session_region_size`).

use core::alloc::Layout;
use core::ffi::c_void;
use core::mem::size_of;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

use crate::abi::z_loaned_config_t;
use crate::config::stating;
use crate::ffi::{guarded, size_into};
use crate::lent::Lent;
use crate::open_measure::measured;
use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_OK};
use crate::sized::{Out, SizedOut};

/// The alignment a region's head lies on; no longer asked of its base.
pub const ZEXT_SESSION_REGION_ALIGN: usize = 16;
/// The bytes from a region's first address on [`ZEXT_SESSION_REGION_ALIGN`] that hold the library's
/// record of it; the arena lies after them.
pub const ZEXT_SESSION_REGION_HEAD_BYTES: usize = 64;

/// The bytes a region's head may take of it, wherever it starts.
const HEAD_ANYWHERE_BYTES: usize = match headed(Layout::new::<()>()) {
    Some(head) => Lent::told(head),
    None => usize::MAX,
};

/// The record's mark: a head the library wrote holds it with the bits below, one never named is
/// all zero.
const MARK: usize = 0x5752_4700;
/// An open is under way over the region, from its claim until it ends, opened or refused.
const OPEN: usize = 1;
/// A session's arena lies in the region, from its reserve until it is given back.
const ARENA: usize = 2;
/// What the open under way asked last is more than the region's bytes.
const SHORT: usize = 4;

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
    let align = if block.align() > ZEXT_SESSION_REGION_ALIGN {
        block.align()
    } else {
        ZEXT_SESSION_REGION_ALIGN
    };
    let Some(bytes) = ZEXT_SESSION_REGION_HEAD_BYTES.checked_add(block.size()) else {
        return None;
    };
    match Layout::from_size_align(bytes, align) {
        Ok(whole) => Some(whole),
        Err(_) => None,
    }
}

/// Where the head of the region at `base` lies: its first address on [`ZEXT_SESSION_REGION_ALIGN`],
/// which the region's address alone says. `None` for a null `base`.
fn head_from(base: *const c_void) -> Option<NonNull<u8>> {
    Lent::on(ZEXT_SESSION_REGION_ALIGN, base.cast_mut())
}

/// The library's record of a region, in its head.
#[repr(C)]
pub(crate) struct RegionHead {
    /// [`MARK`] with [`OPEN`], [`ARENA`] and [`SHORT`]: the region is free when none is set. Each
    /// changes by one atomic step, so an arena given back while its open is still ending, or an
    /// open ending while its arena lives on, leaves the other's bit as it is.
    tag: AtomicUsize,
    /// The bytes of the region, the head among them, as the open that holds it stated them.
    len: AtomicUsize,
    /// What the last open asked of the region, the head among its bytes, fit or not.
    asked: AtomicUsize,
    /// What a session's arena holds of the region, the head among its bytes; 0 when none does.
    held: AtomicUsize,
    /// The head's first byte by the program's own pointer, which reaches the whole region: the arena's
    /// block is lent from it.
    origin: AtomicPtr<u8>,
}

const _: () = assert!(
    size_of::<RegionHead>() <= ZEXT_SESSION_REGION_HEAD_BYTES
        && core::mem::align_of::<RegionHead>() <= ZEXT_SESSION_REGION_ALIGN,
    "the record lies in the head"
);

/// Whether every byte of the head at `base` is zero, read a word at a time through atomics, as
/// the record's own words are read, so a record another open is writing is never read torn.
///
/// # Safety
/// `head` is a region's ([`head_from`]): on [`ZEXT_SESSION_REGION_ALIGN`], with
/// [`ZEXT_SESSION_REGION_HEAD_BYTES`] readable bytes.
unsafe fn head_is_zero(head: NonNull<u8>) -> bool {
    const WORDS: usize = ZEXT_SESSION_REGION_HEAD_BYTES / size_of::<usize>();
    let words = head.as_ptr().cast_const().cast::<AtomicUsize>();
    (0..WORDS).all(|at| {
        // SAFETY: the caller's: word `at` lies in the head, aligned for a word.
        unsafe { &*words.add(at) }.load(Ordering::Acquire) == 0
    })
}

/// Why a region is not one the library may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotARegion {
    /// A null base.
    Null,
    /// A head that holds no record of the library's.
    NoRecord,
}

impl NotARegion {
    fn code(self) -> ZResult {
        match self {
            Self::Null => Z_ERR_NULL,
            Self::NoRecord => Z_EINVAL,
        }
    }
}

impl RegionHead {
    /// The record of the region at `base`, whose head holds one of the library's; a head whose every byte is zero is
    /// taken as a free record when `adopt`, and as none otherwise. A head of the program's whose
    /// mark word alone is zero is not adopted: the record's other words would be the program's
    /// bytes read as what an open asked and what an arena holds.
    ///
    /// # Safety
    /// `base` is null or the start of a region that holds its head ([`head_from`]), which the
    /// program leaves to the library for as long as the program uses the
    /// region with it.
    unsafe fn at(base: *const c_void, adopt: bool) -> Result<&'static Self, NotARegion> {
        let at = head_from(base).ok_or(NotARegion::Null)?;
        // SAFETY: the caller's: the head is the library's, on the record's alignment.
        let head = unsafe { at.cast::<Self>().as_ref() };
        // SAFETY: as above, the head's bytes are readable and aligned for a word.
        if adopt && unsafe { head_is_zero(at) } {
            // A head that is still zero is taken as a free record; a record is left as it is.
            let _ = head
                .tag
                .compare_exchange(0, MARK, Ordering::AcqRel, Ordering::Acquire);
        }
        if head.tag.load(Ordering::Acquire) & !(OPEN | ARENA | SHORT) == MARK {
            Ok(head)
        } else {
            Err(NotARegion::NoRecord)
        }
    }

    /// Take the region whose head `origin` is for one open, stating its `len`: `None` while
    /// another open or a session holds it.
    fn claim(&'static self, origin: NonNull<u8>, len: usize) -> Option<RegionClaim> {
        self.tag
            .compare_exchange(MARK, MARK | OPEN, Ordering::AcqRel, Ordering::Acquire)
            .ok()?;
        self.origin.store(origin.as_ptr(), Ordering::Release);
        self.len.store(len, Ordering::Release);
        Some(RegionClaim { head: self })
    }
}

impl wz_capi_coop::arena::ArenaMemory for RegionHead {
    /// The bytes after the head, aligned as `layout` asks, when the region would hold them wherever
    /// it started and an open has claimed it; what that took of the region is recorded either way.
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
        let whole = headed(layout)?;
        let asked = Lent::told(whole);
        self.asked.store(asked, Ordering::Release);
        self.tag.fetch_and(!SHORT, Ordering::AcqRel);
        if asked > self.len.load(Ordering::Acquire) {
            self.tag.fetch_or(SHORT, Ordering::AcqRel);
            return None;
        }
        self.tag
            .compare_exchange(
                MARK | OPEN,
                MARK | OPEN | ARENA,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .ok()?;
        self.held.store(asked, Ordering::Release);
        let origin = self.origin.load(Ordering::Acquire);
        let past = origin.wrapping_add(ZEXT_SESSION_REGION_HEAD_BYTES);
        // The region's `asked` bytes hold `whole` from any address on, and so `layout` from the
        // first address past the head on its alignment: memory the program handed over until the
        // arena is given back.
        Lent::on(whole.align(), past.cast())
    }

    // The region is the program's again once the session and every entity of it are dropped.
    wz_capi_coop::goes_back_at_the_drop! {
        fn goes_back_at_the_drop(&self) -> bool {
            true
        }
    }

    unsafe fn release(&self, _base: NonNull<u8>, _layout: Layout) {
        self.held.store(0, Ordering::Release);
        self.tag.fetch_and(!ARENA, Ordering::AcqRel);
    }
}

/// An open's hold on a region, from its claim until the open ends: then the region is held by the
/// session's arena where one lies there, and free otherwise.
pub(crate) struct RegionClaim {
    head: &'static RegionHead,
}

impl Drop for RegionClaim {
    fn drop(&mut self) {
        self.head.tag.fetch_and(!(OPEN | SHORT), Ordering::AcqRel);
    }
}

impl RegionClaim {
    /// The code of an open refused for want of the region's bytes, told with how many it lacks;
    /// `None` for one the region did not refuse.
    pub(crate) fn short(&self) -> Option<ZResult> {
        let of = |word: &AtomicUsize| word.load(Ordering::Acquire);
        (of(&self.head.tag) & SHORT != 0)
            .then(|| crate::ffi::short_storage(of(&self.head.asked), of(&self.head.len)))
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

/// A region a config names (`zext_config_set_session_region`).
#[derive(Clone, Copy)]
pub(crate) struct SessionRegion {
    head: &'static RegionHead,
    /// The head's first byte, by the program's own pointer ([`RegionHead::origin`]).
    origin: NonNull<u8>,
    /// The bytes of the region, from the address the program handed it at.
    len: usize,
}

// SAFETY: the region is the program's memory handed to the library (`zext_config_set_session_region`),
// reached through the record's atomics and, for the arena's block, by the one open that claims it.
unsafe impl Send for SessionRegion {}
// SAFETY: as for `Send`: a shared region is read only through the record's atomics.
unsafe impl Sync for SessionRegion {}

impl SessionRegion {
    /// The memory the open's arena is reserved from, the region taken for that open: `None`
    /// while another open or a session holds it.
    pub(crate) fn claim(self) -> Option<(wz_capi_coop::arena::AnyMemory, RegionClaim)> {
        let claim = self.head.claim(self.origin, self.len)?;
        Some((wz_capi_coop::arena::AnyMemory::of(self.head), claim))
    }
}

/// The session opened from `config` reserves its arena in the `len` bytes at `base`, any address,
/// after the library's record of the region in its head, the `ZEXT_SESSION_REGION_HEAD_BYTES` from its
/// first address on `ZEXT_SESSION_REGION_ALIGN`. A second call replaces the first. `Z_OK`;
/// `Z_ERR_NULL` for a NULL config or base; `Z_EINVAL` for a `len` that a head may fill, or a head
/// that is neither zero nor a record of the library's; `ZEXT_ERR_UNSUPPORTED` on the tokio engine, whose session
/// lies in no arena.
///
/// # Safety
/// `config` is null or a loaned config. `base` is null or the start of `len` writable bytes the
/// program leaves to the library from this call: the head for as long as it reads the region's
/// record, the rest while a session's arena holds it.
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_session_region(
    config: *mut z_loaned_config_t,
    base: *mut c_void,
    len: usize,
) -> ZResult {
    stating(config, |state| {
        let origin = head_from(base).ok_or(Z_ERR_NULL)?;
        if len <= HEAD_ANYWHERE_BYTES {
            return Err(crate::ffi::short_storage(HEAD_ANYWHERE_BYTES + 1, len));
        }
        // The caller's: `len` bytes at `base`, past the head wherever they start.
        let head = RegionHead::at(base, true).map_err(|refused| refused.code())?;
        state.region = Some(SessionRegion { head, origin, len });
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
        // SAFETY: the caller's.
        let block = unsafe { measured(config) }.and_then(|(measure, code)| measure.block(code));
        let bytes = block.map(|block| region_for(block).map(|(bytes, _)| bytes));
        // SAFETY: the caller's.
        unsafe { size_into(out, bytes) }
    })
}

/// The library's record of the region at `base`, as `zext_session_region_get_state` reports it, into
/// a struct the program sized (`crate::sized`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct zext_session_region_state_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// What the last open over the region asked of it, the head among its bytes, fit or not.
    pub asked_bytes: usize,
    /// What a session's arena holds of the region now, the head among its bytes; 0 when it is
    /// the program's again.
    pub held_bytes: usize,
}

// SAFETY: `#[repr(C)]` with `struct_size` first.
unsafe impl SizedOut for zext_session_region_state_t {
    const BASE: usize = size_of::<Self>();
}

/// The library's record of the region at `base`, in `out`. `Z_OK`; `Z_ERR_NULL` for a NULL
/// argument; `Z_EINVAL` for a `struct_size` short of the struct, or a head that holds no record of the
/// library's. A refusal writes nothing.
///
/// # Safety
/// `base` is null or a region a config was handed (`zext_config_set_session_region`), or readable bytes
/// that hold a head wherever they start; `out` is null or a struct of
/// `struct_size` writable bytes.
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
        // SAFETY: the caller's.
        let head = match unsafe { RegionHead::at(base, false) } {
            Ok(head) => head,
            Err(refused) => return refused.code(),
        };
        out.put(&zext_session_region_state_t {
            struct_size: 0,
            asked_bytes: head.asked.load(Ordering::Acquire),
            held_bytes: head.held.load(Ordering::Acquire),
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

    /// A region never named holds no record, and the state door refuses a NULL argument, a short
    /// struct. Turned red by a head of zeros read as a record.
    #[test]
    fn a_region_never_named_has_no_record_to_read() {
        let memory = region();
        let base = core::ptr::from_mut(memory).cast::<c_void>().cast_const();
        assert_eq!(state(base), Err(Z_EINVAL));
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

    /// The config door refuses a NULL config or base, a length a head may fill and a head that is neither zero nor a record, and leaves such a head as it was; a
    /// region it takes holds a free record. Turned red by a head of the program's overwritten.
    #[test]
    fn the_config_door_takes_only_a_region_the_library_may_use() {
        let mut cfg: crate::abi::z_owned_config_t = unsafe { core::mem::zeroed() };
        // SAFETY: each pointer is live or the null case the door refuses.
        unsafe {
            assert_eq!(crate::z_config_default(&mut cfg), Z_OK);
            let config = crate::z_config_loan_mut(&mut cfg);
            let memory = region();
            let base = core::ptr::from_mut(memory).cast::<c_void>();
            let len = size_of::<Region>();
            assert_eq!(
                zext_config_set_session_region(core::ptr::null_mut(), base, len),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_config_set_session_region(config, core::ptr::null_mut(), len),
                Z_ERR_NULL
            );
            {
                assert_eq!(
                    zext_config_set_session_region(config, base, HEAD_ANYWHERE_BYTES),
                    Z_EINVAL
                );
                let foreign = region();
                foreign.0[0] = 0x7F;
                let foreign_base = core::ptr::from_mut(foreign).cast::<c_void>();
                assert_eq!(
                    zext_config_set_session_region(config, foreign_base, len),
                    Z_EINVAL
                );
                assert_eq!(
                    foreign.0[0], 0x7F,
                    "a head of the program's is left as it was"
                );
                assert_eq!(zext_config_set_session_region(config, base, len), Z_OK);
                assert_eq!(
                    state(base.cast_const()),
                    Ok(zext_session_region_state_t {
                        struct_size: size_of::<zext_session_region_state_t>(),
                        asked_bytes: 0,
                        held_bytes: 0,
                    })
                );
                assert_eq!(
                    zext_config_set_session_region(config, base, len),
                    Z_OK,
                    "a second call over the record replaces the first"
                );
            }
            crate::z_config_drop(crate::z_config_move(&mut cfg));
        }
    }

    /// A head whose mark word is zero and whose other bytes are not is the program's and not a
    /// zero head: the config door refuses it and leaves it as it was, and the state door finds no
    /// record in it, whether the byte that is set lies in the record's words or past them in the
    /// head. The CONTROL is the same region with that byte zero, which the door takes. Turned red
    /// by an adoption that reads the mark word alone, which took the program's bytes as the
    /// record's.
    #[test]
    fn a_head_zero_in_its_mark_word_alone_is_not_taken() {
        let mut cfg: crate::abi::z_owned_config_t = unsafe { core::mem::zeroed() };
        // SAFETY: `cfg` is writable; each region is live, aligned and longer than the head.
        unsafe {
            assert_eq!(crate::z_config_default(&mut cfg), Z_OK);
            let config = crate::z_config_loan_mut(&mut cfg);
            let len = size_of::<Region>();
            for set in [
                size_of::<usize>(),
                2 * size_of::<usize>(),
                ZEXT_SESSION_REGION_HEAD_BYTES - 1,
            ] {
                let memory = region();
                memory.0[set] = 0x5A;
                let base = core::ptr::from_mut(memory).cast::<c_void>();
                assert_eq!(
                    zext_config_set_session_region(config, base, len),
                    Z_EINVAL,
                    "a head with byte {set} set"
                );
                assert_eq!(
                    memory.0[set], 0x5A,
                    "a head of the program's is left as it was"
                );
                assert!(
                    memory.0[..size_of::<usize>()].iter().all(|&b| b == 0),
                    "no mark was written over byte {set}'s head"
                );
                assert_eq!(state(base.cast_const()), Err(Z_EINVAL));
                // Through the region's pointer: a write by its name would end the pointer the
                // door is handed again below.
                base.cast::<u8>().add(set).write(0);
                assert_eq!(
                    zext_config_set_session_region(config, base, len),
                    Z_OK,
                    "CONTROL: the same head zero is taken"
                );
            }
            crate::z_config_drop(crate::z_config_move(&mut cfg));
        }
    }

    /// A region starts at any address, and its record is found again from that address alone: the
    /// bytes before the head are neither read nor written, a second config of the same address meets
    /// the first one's record, and an arena asks the same of it from every one, lies in what it
    /// asked and is refused a byte less. Turned red by a head read where the region starts, a place
    /// that hangs on more than the address, or bytes asked that do.
    #[test]
    fn a_region_is_found_again_wherever_it_starts() {
        use wz_capi_coop::arena::ArenaMemory;
        let arena = Layout::from_size_align(256, 64).expect("a layout");
        let asked = Lent::told(headed(arena).expect("a layout"));
        for from in 0..ZEXT_SESSION_REGION_ALIGN {
            let mut cfg: crate::abi::z_owned_config_t = unsafe { core::mem::zeroed() };
            let memory = region();
            memory.0.fill(0xA5);
            let start = core::ptr::from_mut(memory).cast::<u8>().wrapping_add(from);
            let skipped = from.next_multiple_of(ZEXT_SESSION_REGION_ALIGN) - from;
            // SAFETY: the head and the bytes around it lie in the region, which is leaked.
            unsafe {
                start
                    .add(skipped)
                    .write_bytes(0, ZEXT_SESSION_REGION_HEAD_BYTES);
                assert_eq!(crate::z_config_default(&mut cfg), Z_OK);
                let config = crate::z_config_loan_mut(&mut cfg);
                for named in 0..2 {
                    let set = zext_config_set_session_region(config, start.cast(), asked);
                    assert_eq!(set, Z_OK, "from {from}, named {named}");
                }
                crate::z_config_drop(crate::z_config_move(&mut cfg));

                let base = start.cast::<c_void>().cast_const();
                let head = RegionHead::at(base, false).expect("the record the door made");
                let origin = head_from(base).expect("not null");
                for (len, fits) in [(asked - 1, false), (asked, true)] {
                    let claim = head.claim(origin, len).expect("a free region");
                    let block = head.reserve(arena);
                    assert_eq!(
                        state(base).expect("found").asked_bytes,
                        asked,
                        "from {from}"
                    );
                    assert_eq!(block.is_some(), fits, "{len} bytes from {from}");
                    let Some(block) = block else { continue };
                    let again = RegionHead::at(base, true).expect("found again");
                    assert!(again.claim(origin, len).is_none(), "held, from {from}");
                    let at = block.as_ptr() as usize - start as usize;
                    assert!((block.as_ptr() as usize).is_multiple_of(64));
                    assert!(at >= skipped + ZEXT_SESSION_REGION_HEAD_BYTES && at + 256 <= asked);
                    head.release(block, arena);
                    drop(claim);
                }
                assert!(
                    (0..skipped).all(|at| start.add(at).read() == 0xA5),
                    "what the alignment skips is the program's, from {from}"
                );
            }
        }
    }

    /// One open at a time claims a region; its arena lies past the head when it fits, what it
    /// asked recorded either way; the region is free again only once both the open has ended and
    /// the arena is given back, in either order. Turned red by an open's end that frees a region
    /// whose arena still lies there.
    #[test]
    fn a_region_holds_one_arena_and_is_free_once_open_and_arena_end() {
        use wz_capi_coop::arena::ArenaMemory;
        let memory = region();
        let origin = NonNull::from(&mut *memory).cast::<u8>();
        let base = origin.as_ptr().cast::<c_void>().cast_const();
        let len = size_of::<Region>();
        // SAFETY: a live region, aligned, longer than the head.
        let head = unsafe { RegionHead::at(base, true) }.expect("a zero head is taken");

        let claim = head.claim(origin, len).expect("a free region");
        assert!(head.claim(origin, len).is_none(), "one open at a time");
        let too_large = Layout::from_size_align(len, 16).expect("a layout");
        assert_eq!(head.reserve(too_large), None);
        let asked = state(base).expect("a record").asked_bytes;
        assert_eq!(asked, HEAD_ANYWHERE_BYTES + len);
        let fits = Layout::from_size_align(256, 16).expect("a layout");
        let block = head.reserve(fits).expect("it fits past the head");
        assert_eq!(
            block.as_ptr() as usize - origin.as_ptr() as usize,
            ZEXT_SESSION_REGION_HEAD_BYTES
        );
        let held = state(base).expect("a record");
        let took = HEAD_ANYWHERE_BYTES + 256;
        assert_eq!((held.asked_bytes, held.held_bytes), (took, took));

        // The open ends first: the arena still lies there.
        drop(claim);
        assert!(head.claim(origin, len).is_none(), "the arena holds it");
        // SAFETY: the block the reserve gave, given back once.
        unsafe { head.release(block, fits) };
        assert_eq!(state(base).expect("a record").held_bytes, 0);

        // The arena goes first: the open still holds it until it ends.
        let claim = head.claim(origin, len).expect("free again");
        let block = head.reserve(fits).expect("it fits");
        // SAFETY: as above.
        unsafe { head.release(block, fits) };
        assert!(head.claim(origin, len).is_none(), "the open holds it");
        drop(claim);
        assert!(head.claim(origin, len).is_some(), "free once both ended");
    }
}
