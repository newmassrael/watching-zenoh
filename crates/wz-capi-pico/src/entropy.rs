// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_entropy_*` and `zext_config_set_entropy`: an entropy source the program supplies, which
//! every random draw of a session opened from a config naming it reads in place of the operating
//! system's generator.
//!
//! A door wz has and zenoh-pico does not, so each is `zext_*`, declared in `zext.h`, and part
//! of the unstable surface: the `entropy-source` capability implies `unstable-api`.
//!
//! A session draws its random bytes from one source the engine is handed at the open: its zid when
//! the config states none, the key its cookies are sealed with, the nonces of its handshakes and the
//! first sequence numbers of its links. A program that runs its sessions in a simulation of its own
//! (seeded, replayed, or with the system's generator made to fail so a hidden draw shows) hands the
//! library that source; a session opened from a config given it draws every random byte from it,
//! and one opened from a config given none draws from the operating system's generator as before.
//!
//! # Who owns the source
//!
//! As with a time base the program supplies (`crate::time_base`): the program makes it
//! (`zext_entropy_new_in`) and holds it, a config given it holds a reference, and so does a session
//! opened from that config, for as long as it runs. The program's `drop(context)` runs once, when
//! the last of them goes.

use core::ffi::c_void;
use core::mem::ManuallyDrop;

use wz_session_core::entropy::{EntropyHolding, EntropySource, EntropyUnavailable, SharedDraw};
use wz_session_core::program_storage::StorageHold;

use crate::abi::z_loaned_config_t;
use crate::config::stating;
use crate::ffi::{guard_val, guarded, size_into};
use crate::lent::Lent;
use crate::result::{ZResult, Z_ERR_NULL, Z_OK};

/// The program's fill: `len` random bytes written at `buf`, Z_OK once every one is written. Any
/// other answer is a source that gave none, which the draw that asked refuses as the operating
/// system's failing generator is refused.
pub type zext_entropy_fill_fn =
    unsafe extern "C" fn(context: *mut c_void, buf: *mut u8, len: usize) -> ZResult;

/// The program's `drop(context)`, run once when the source is gone.
pub type zext_entropy_drop_fn = unsafe extern "C" fn(context: *mut c_void);

/// The calls the program supplies. `fill` is required; `drop` may be NULL. `struct_size` is the
/// program's `sizeof` of the struct (`crate::sized`): a call added later lies past the base, and a
/// program's table that ends before it has it as NULL.
#[repr(C)]
pub struct zext_entropy_t {
    pub struct_size: usize,
    pub context: *mut c_void,
    pub fill: Option<zext_entropy_fill_fn>,
    pub drop: Option<zext_entropy_drop_fn>,
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and every field's zero is its absent value (a null
// context, a NULL call).
unsafe impl crate::sized_in::SizedIn for zext_entropy_t {
    /// The table up to its required call, `fill`: `drop` may be absent.
    const BASE: usize = core::mem::offset_of!(zext_entropy_t, drop);
}

/// An owned entropy source: the handle in its one word, null for the gravestone.
#[repr(C)]
pub struct zext_owned_entropy_t {
    pub(crate) handle: *mut c_void,
}

/// A loaned entropy source: the owned layout, so the loan is a pointer cast.
#[repr(C)]
pub struct zext_loaned_entropy_t {
    pub(crate) handle: *mut c_void,
}

/// A moved entropy source (pico's `z_moved_*_t` shape).
#[repr(C)]
pub struct zext_moved_entropy_t {
    pub(crate) _this: zext_owned_entropy_t,
}

impl zext_owned_entropy_t {
    fn null_value() -> Self {
        Self {
            handle: core::ptr::null_mut(),
        }
    }
}

/// The program's calls, as a session's draws read them. The program's own `drop(context)` runs
/// when this does, which is when the last hold of the source goes.
struct ProgramEntropy {
    context: *mut c_void,
    fill: zext_entropy_fill_fn,
    drop: Option<zext_entropy_drop_fn>,
}

// SAFETY: the context and the function pointers are the program's, and the header's threading
// contract is the program's promise that its fill may be made from any thread of the library, by
// several at once.
unsafe impl Send for ProgramEntropy {}
// SAFETY: as above; the calls hold no state of their own, so a shared reference adds nothing.
unsafe impl Sync for ProgramEntropy {}

impl Drop for ProgramEntropy {
    fn drop(&mut self) {
        if let Some(drop) = self.drop {
            // SAFETY: the program's drop, once, after the last fill.
            unsafe { drop(self.context) }
        }
    }
}

/// A hold of a source the program supplies: the program's handle, a config's and a session's are
/// each one.
#[derive(Clone)]
pub(crate) struct EntropyHold(StorageHold<ProgramEntropy>);

impl EntropySource for EntropyHold {
    fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        self.fill(buf)
    }
}

impl EntropyHold {
    /// Fill `buf` from the program's calls, through a shared reference: the header's threading
    /// contract lets several threads fill at once.
    fn fill(&self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        if buf.is_empty() {
            return Ok(());
        }
        let calls = &*self.0;
        // SAFETY: the program's fill, with its own context, over `buf.len()` writable bytes.
        match unsafe { (calls.fill)(calls.context, buf.as_mut_ptr(), buf.len()) } {
            Z_OK => Ok(()),
            _ => Err(EntropyUnavailable),
        }
    }
}

/// Where a session draws its random bytes: the source the config named, or the operating system's
/// generator when it named none. One type for both, so the engine a build opens is one whichever
/// the config holds.
pub(crate) enum SessionEntropy {
    Program(EntropyHold),
    Host(crate::coop_host::Entropy),
}

impl EntropySource for SessionEntropy {
    fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        match self {
            Self::Program(hold) => hold.fill(buf),
            Self::Host(host) => {
                // A test of a world with no randomness of the system's refuses it on its thread.
                #[cfg(test)]
                if tests::system_refused() {
                    return Err(EntropyUnavailable);
                }
                host.try_fill_bytes(buf)
            }
        }
    }
}

/// The program's source is filled through a shared reference, so the session's draws need no lock
/// for it where the host's need none either: the source then holds as the host's alone would.
impl EntropyHolding for SessionEntropy {
    const SHARED: Option<SharedDraw<Self>> = if HOST_SHARED.is_some() {
        Some(SharedDraw::new(Self::fill_shared))
    } else {
        None
    };
}

/// The host's draw through a shared reference, `None` where the host's source needs an exclusive
/// one.
const HOST_SHARED: Option<SharedDraw<crate::coop_host::Entropy>> =
    <crate::coop_host::Entropy as EntropyHolding>::SHARED;

impl SessionEntropy {
    /// Fill `buf` through a shared reference: the draw [`EntropyHolding::SHARED`] states, and
    /// only where the host's source states one of its own.
    fn fill_shared(&self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        match self {
            Self::Program(hold) => hold.fill(buf),
            Self::Host(host) => {
                #[cfg(test)]
                if tests::system_refused() {
                    return Err(EntropyUnavailable);
                }
                HOST_SHARED.ok_or(EntropyUnavailable)?.draw(host, buf)
            }
        }
    }
}

/// The source a session opened with `held`, a config's, draws from: that, or the operating
/// system's when the config named none.
pub(crate) fn session_entropy(held: Option<EntropyHold>) -> SessionEntropy {
    held.map_or_else(
        || SessionEntropy::Host(crate::coop_host::entropy()),
        SessionEntropy::Program,
    )
}

/// The hold behind a loan, lent, or `None` for a null loan or a gravestone.
///
/// # Safety
/// `this_` is null or a loan of a live owned entropy source.
unsafe fn hold_of(this_: *const zext_loaned_entropy_t) -> Option<ManuallyDrop<EntropyHold>> {
    if this_.is_null() || (*this_).handle.is_null() {
        return None;
    }
    Some(ManuallyDrop::new(EntropyHold(ManuallyDrop::into_inner(
        StorageHold::lent((*this_).handle),
    ))))
}

/// The bytes of storage an entropy source takes, written to `out`: as many wherever the storage
/// starts.
///
/// Z_OK; Z_ERR_NULL for a NULL `out`.
///
/// # Safety
/// `out` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_entropy_storage_size(out: *mut usize) -> ZResult {
    // SAFETY: the caller's.
    guarded(|| unsafe {
        size_into(
            out,
            Ok(Some(Lent::told(StorageHold::<ProgramEntropy>::LAYOUT))),
        )
    })
}

/// An entropy source over the program's calls in `entropy`, which are copied no further than its
/// `struct_size` (`crate::sized_in::read_in`), lying in the `len` bytes at `storage`. `this_` holds
/// the gravestone on every error, and the storage is then untouched.
///
/// Z_OK; Z_ERR_NULL for a NULL `this_`, `storage` or `entropy`, or a NULL `fill`; Z_EINVAL for a
/// `struct_size` short of `fill`, or a `len` short of what `zext_entropy_storage_size` says;
/// ZEXT_ERR_UNSUPPORTED for a `struct_size` past this build's table with a call set this build does
/// not have.
///
/// # Safety
/// `this_` is writable; `storage` is null or writable for `len` bytes, and stays where it is and is
/// used for nothing else until the source's `drop(context)` ran; `entropy` is null or holds
/// `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_entropy_new_in(
    this_: *mut zext_owned_entropy_t,
    storage: *mut c_void,
    len: usize,
    entropy: *const zext_entropy_t,
) -> ZResult {
    guarded(|| {
        if this_.is_null() {
            return Z_ERR_NULL;
        }
        *this_ = zext_owned_entropy_t::null_value();
        if storage.is_null() {
            return Z_ERR_NULL;
        }
        let calls = match crate::sized_in::read_in(entropy) {
            Ok(calls) => calls,
            Err(code) => return code,
        };
        let Some(fill) = calls.fill else {
            return Z_ERR_NULL;
        };
        // Judged before the source is made, whose drop is the program's.
        let layout = StorageHold::<ProgramEntropy>::LAYOUT;
        let Some(at) = Lent::lay_in(storage, len, layout) else {
            return crate::ffi::short_storage(Lent::told(layout), len);
        };
        // The program's drop runs when the last hold goes: the program's, a config's or a
        // session's.
        let source = ProgramEntropy {
            context: calls.context,
            fill,
            drop: calls.drop,
        };
        let hold = StorageHold::place_at(at, source);
        *this_ = zext_owned_entropy_t {
            handle: hold.into_raw(),
        };
        Z_OK
    })
}

/// The session opened from `config` draws its random bytes from `entropy`. A second call replaces
/// the first. The config holds a reference: the program may drop its own source after this.
///
/// Z_OK; Z_ERR_NULL for a NULL config, a NULL source or a gravestone.
///
/// # Safety
/// `config` is null or a loaned config; `entropy` is null or a loan of a live source.
#[no_mangle]
pub unsafe extern "C" fn zext_config_set_entropy(
    config: *mut z_loaned_config_t,
    entropy: *const zext_loaned_entropy_t,
) -> ZResult {
    stating(config, |state| {
        let hold = hold_of(entropy).ok_or(Z_ERR_NULL)?;
        state.entropy = Some(EntropyHold::clone(&hold));
        Ok(())
    })
}

/// The loan of an entropy source: a cast.
///
/// # Safety
/// `this_` is null or an owned entropy source.
#[no_mangle]
pub unsafe extern "C" fn zext_entropy_loan(
    this_: *const zext_owned_entropy_t,
) -> *const zext_loaned_entropy_t {
    this_.cast::<zext_loaned_entropy_t>()
}

/// The moved form of an entropy source, for `zext_entropy_drop`: a cast, which nulls nothing.
///
/// # Safety
/// `this_` is null or an owned entropy source.
#[no_mangle]
pub unsafe extern "C" fn zext_entropy_move(
    this_: *mut zext_owned_entropy_t,
) -> *mut zext_moved_entropy_t {
    this_.cast::<zext_moved_entropy_t>()
}

/// Release the program's reference and leave the gravestone. The configs and sessions that hold
/// the source keep it; the program's `drop(context)` runs when the last of them goes. A second
/// drop, and a drop of the gravestone, do nothing.
///
/// # Safety
/// `this_` is null or a moved entropy source.
#[no_mangle]
pub unsafe extern "C" fn zext_entropy_drop(this_: *mut zext_moved_entropy_t) {
    crate::abi::owned_row!(drop zext_owned_entropy_t, zext_entropy_drop);
    crate::abi::obj_drop(this_.cast(), <zext_owned_entropy_t>::facts());
}

/// Let go of the source a live handle holds.
///
/// # Safety
/// `handle` is a live handle of the type, let go of once.
unsafe fn free_entropy(handle: *mut c_void) {
    drop(StorageHold::<ProgramEntropy>::from_raw(handle));
}

crate::abi::impl_type_facts!(
    zext_owned_entropy_t,
    Some(free_entropy as unsafe fn(*mut c_void))
);

/// Write the gravestone.
///
/// # Safety
/// `this_` is null or writable.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_entropy_null(this_: *mut zext_owned_entropy_t) {
    crate::abi::owned_row!(null zext_owned_entropy_t, zext_internal_entropy_null);
    if !this_.is_null() {
        *this_ = zext_owned_entropy_t::null_value();
    }
}

/// Whether the slot holds an entropy source.
///
/// # Safety
/// `this_` is null or an owned entropy source.
#[no_mangle]
pub unsafe extern "C" fn zext_internal_entropy_check(this_: *const zext_owned_entropy_t) -> bool {
    crate::abi::owned_row!(check zext_owned_entropy_t, zext_internal_entropy_check);
    guard_val(|| !this_.is_null() && !(*this_).handle.is_null())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::short_storage::lies_in_what_it_was_told;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use wz_host_test_support::program_storage::ProgramStorage;

    use crate::abi::z_owned_config_t;
    use crate::config::{
        z_config_default, z_config_drop, z_config_loan_mut, z_config_move, ConfigState,
    };

    std::thread_local! {
        /// Whether the system's randomness is refused on this thread (`in_the_world::SystemRefused`).
        static SYSTEM_REFUSED: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
    }

    /// Whether a test refuses the system's randomness on this thread.
    pub(super) fn system_refused() -> bool {
        SYSTEM_REFUSED.with(core::cell::Cell::get)
    }

    /// A seeded source of the program's: a xorshift stream from `state`, how many fills it made
    /// and how many bytes they asked, whether it refuses, and how often its drop ran.
    #[derive(Default)]
    struct Program {
        state: AtomicU64,
        fills: AtomicUsize,
        asked: AtomicUsize,
        refuses: bool,
        drops: AtomicUsize,
    }

    impl Program {
        fn seeded(seed: u64) -> Self {
            Self {
                state: AtomicU64::new(seed),
                ..Self::default()
            }
        }
    }

    unsafe extern "C" fn fill(context: *mut c_void, buf: *mut u8, len: usize) -> ZResult {
        let program = &*(context as *const Program);
        program.fills.fetch_add(1, Ordering::SeqCst);
        program.asked.fetch_add(len, Ordering::SeqCst);
        if program.refuses {
            return crate::result::Z_ERR_GENERIC;
        }
        for at in 0..len {
            let mut x = program.state.load(Ordering::SeqCst);
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            program.state.store(x, Ordering::SeqCst);
            *buf.add(at) = x as u8;
        }
        Z_OK
    }

    unsafe extern "C" fn dropped(context: *mut c_void) {
        (*(context as *const Program))
            .drops
            .fetch_add(1, Ordering::SeqCst);
    }

    fn calls(program: &Program) -> zext_entropy_t {
        zext_entropy_t {
            struct_size: core::mem::size_of::<zext_entropy_t>(),
            context: program as *const Program as *mut c_void,
            fill: Some(fill),
            drop: Some(dropped),
        }
    }

    fn null_entropy() -> zext_owned_entropy_t {
        zext_owned_entropy_t::null_value()
    }

    /// A program's storage for a source, which no source lies in yet.
    fn storage() -> ProgramStorage {
        ProgramStorage::of(zext_entropy_storage_size)
    }

    /// The source over `calls` in `storage`, made in `entropy`, or the refusal's code.
    ///
    /// # Safety
    /// `storage` holds no source, and outlives the one made; `calls` is null or as the door reads it.
    unsafe fn made(
        entropy: *mut zext_owned_entropy_t,
        storage: &ProgramStorage,
        calls: *const zext_entropy_t,
    ) -> ZResult {
        // SAFETY: the caller's.
        unsafe { zext_entropy_new_in(entropy, storage.at(), storage.bytes(), calls) }
    }

    /// A source lies in as many bytes as the size call says wherever they start, and in one fewer
    /// from nowhere: `Z_EINVAL`, the slot left the gravestone, nothing written of the storage and
    /// nothing of the program's called. Turned red by a size that leaves out what the alignment may
    /// skip, or by a door that calls the program's drop for a source it did not make.
    #[test]
    fn a_source_lies_in_the_storage_it_was_told_wherever_it_starts() {
        let program = Program::seeded(7);
        let mut taken = 0;
        let lay = |at: *mut c_void, len: usize| {
            let mut entropy = zext_owned_entropy_t {
                handle: core::ptr::NonNull::dangling().as_ptr(),
            };
            // SAFETY: a slot of the test's, a storage of `len` bytes and a whole table.
            unsafe {
                let code = zext_entropy_new_in(&mut entropy, at, len, &calls(&program));
                assert_eq!(zext_internal_entropy_check(&entropy), code == Z_OK);
                assert_eq!(program.drops.load(Ordering::SeqCst), taken);
                taken += usize::from(code == Z_OK);
                zext_entropy_drop(zext_entropy_move(&mut entropy));
                assert_eq!(program.drops.load(Ordering::SeqCst), taken);
                code
            }
        };
        // SAFETY: `lay` dropped the one hold of the source it made.
        unsafe { lies_in_what_it_was_told(zext_entropy_storage_size, lay) };
        assert_ne!(taken, 0, "CONTROL: a source was made");
        // SAFETY: a null count is refused.
        assert_eq!(
            unsafe { zext_entropy_storage_size(core::ptr::null_mut()) },
            Z_ERR_NULL
        );
    }

    /// The program's table is read no further than its `struct_size`: this build's table whole, a
    /// table that ends after `fill` (its `drop` then absent, so not run), a longer one with its
    /// tail zero, each made a source; a size short of `fill` and 0 refused, a longer table with a
    /// byte set past this build's refused, each leaving the gravestone. Turned red by a door that
    /// reads the whole table whatever its size, or skips the tail's check.
    #[test]
    fn the_programs_table_is_read_by_its_size() {
        let program = Program::default();
        let mut taken = 0;
        // Each source made is dropped before the next is, so one storage serves them in turn.
        let storage = storage();
        crate::sized_in::the_size_rule_holds(&calls(&program), Z_OK, |at| {
            let mut entropy = null_entropy();
            // SAFETY: `entropy` is writable, the storage holds no source and `at` holds its
            // `struct_size` bytes.
            let code = unsafe { made(&mut entropy, &storage, at) };
            // SAFETY: `entropy` is a live slot.
            let live = unsafe { zext_internal_entropy_check(&entropy) };
            assert_eq!(live, code == Z_OK);
            if live {
                taken += 1;
                // SAFETY: a live source, dropped once.
                unsafe { zext_entropy_drop(zext_entropy_move(&mut entropy)) };
            }
            code
        });
        assert_eq!(taken, 3, "the whole, the base and the zero-tailed tables");
        assert_eq!(
            program.drops.load(Ordering::SeqCst),
            2,
            "a table of the base has no drop to run"
        );
    }

    /// A NULL slot, a NULL storage, a NULL table and a table without its fill are refused, the
    /// slot left the gravestone, the storage unwritten and nothing of the program's run. Turned red
    /// by a door that makes a source without a fill or a storage, or leaves what the slot held.
    #[test]
    fn a_null_slot_storage_calls_or_fill_is_refused_with_the_gravestone_left() {
        let program = Program::default();
        let storage = storage();
        unsafe {
            assert_eq!(
                made(core::ptr::null_mut(), &storage, &calls(&program)),
                Z_ERR_NULL
            );
            let mut entropy = zext_owned_entropy_t {
                handle: core::ptr::NonNull::dangling().as_ptr(),
            };
            assert_eq!(
                zext_entropy_new_in(
                    &mut entropy,
                    core::ptr::null_mut(),
                    usize::MAX,
                    &calls(&program)
                ),
                Z_ERR_NULL
            );
            assert!(!zext_internal_entropy_check(&entropy));
            assert_eq!(made(&mut entropy, &storage, core::ptr::null()), Z_ERR_NULL);
            assert!(!zext_internal_entropy_check(&entropy));
            let no_fill = zext_entropy_t {
                fill: None,
                ..calls(&program)
            };
            assert_eq!(made(&mut entropy, &storage, &no_fill), Z_ERR_NULL);
            assert!(!zext_internal_entropy_check(&entropy));
        }
        // SAFETY: no source was made in it.
        let untouched = unsafe { storage.is_untouched() };
        assert!(untouched, "a refused source writes nothing of the storage");
        assert_eq!(program.drops.load(Ordering::SeqCst), 0);
        assert_eq!(program.fills.load(Ordering::SeqCst), 0);
    }

    /// A config refuses a NULL source and a gravestone, and holds none after. Turned red by a door
    /// that writes a hold of a null handle.
    #[test]
    fn a_config_refuses_a_null_or_a_gravestone() {
        let gravestone = null_entropy();
        unsafe {
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zext_config_set_entropy(z_config_loan_mut(&mut config), core::ptr::null()),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_config_set_entropy(
                    z_config_loan_mut(&mut config),
                    zext_entropy_loan(&gravestone)
                ),
                Z_ERR_NULL
            );
            assert!((*(config.handle as *const ConfigState)).entropy.is_none());
            assert_eq!(
                zext_config_set_entropy(core::ptr::null_mut(), zext_entropy_loan(&gravestone)),
                Z_ERR_NULL
            );
            z_config_drop(z_config_move(&mut config));
        }
    }

    /// The config's hold draws from the program, and the program's drop runs once, when the last
    /// holder goes, not at the program's own drop while a config still holds the source. Turned red
    /// by a drop that runs with the program's handle, or not at all.
    #[test]
    fn the_programs_drop_runs_once_when_the_last_holder_goes() {
        let program = Program::seeded(7);
        let storage = storage();
        unsafe {
            let mut entropy = null_entropy();
            assert_eq!(made(&mut entropy, &storage, &calls(&program)), Z_OK);
            let mut config: z_owned_config_t = core::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            assert_eq!(
                zext_config_set_entropy(
                    z_config_loan_mut(&mut config),
                    zext_entropy_loan(&entropy)
                ),
                Z_OK
            );
            let mut held = (*(config.handle as *const ConfigState))
                .entropy
                .clone()
                .expect("the config holds the source");
            let mut drawn = [0u8; 4];
            held.try_fill_bytes(&mut drawn)
                .expect("the program's fill gives");
            assert_eq!(
                program.asked.load(Ordering::SeqCst),
                4,
                "drawn from the program"
            );
            drop(held);

            zext_entropy_drop(zext_entropy_move(&mut entropy));
            assert!(!zext_internal_entropy_check(&entropy));
            assert_eq!(
                program.drops.load(Ordering::SeqCst),
                0,
                "the config still holds it"
            );
            zext_entropy_drop(zext_entropy_move(&mut entropy));

            z_config_drop(z_config_move(&mut config));
            assert_eq!(program.drops.load(Ordering::SeqCst), 1);
        }
    }

    /// A draw of no bytes asks the program nothing, and a fill that answers other than Z_OK is a
    /// source that gave none. Turned red by a draw that reads a refused fill as given.
    #[test]
    fn a_refused_fill_is_a_source_that_gave_none() {
        let program = Program {
            refuses: true,
            ..Program::default()
        };
        let storage = storage();
        unsafe {
            let mut entropy = null_entropy();
            assert_eq!(made(&mut entropy, &storage, &calls(&program)), Z_OK);
            let mut held =
                EntropyHold::clone(&hold_of(zext_entropy_loan(&entropy)).expect("a live source"));
            assert_eq!(held.try_fill_bytes(&mut []), Ok(()));
            assert_eq!(program.fills.load(Ordering::SeqCst), 0, "nothing asked");
            assert_eq!(held.try_fill_bytes(&mut [0u8; 8]), Err(EntropyUnavailable));
            drop(held);
            zext_entropy_drop(zext_entropy_move(&mut entropy));
        }
    }

    /// A session's source states a draw through a shared reference exactly where the host's source
    /// states one, and that draw reaches the program's fill, as the exclusive draw does, with the
    /// stream the program gives. Turned red by a shared draw stated where the host's needs an
    /// exclusive one, by none where the host's has one, or by a shared draw that misses the
    /// program's fill.
    #[test]
    fn a_sessions_source_shares_its_draw_where_the_hosts_does() {
        assert_eq!(
            SessionEntropy::SHARED.is_some(),
            <crate::coop_host::Entropy as EntropyHolding>::SHARED.is_some()
        );
        let Some(shared) = SessionEntropy::SHARED else {
            return;
        };
        let (first, second) = (Program::seeded(9), Program::seeded(9));
        let (storage_one, storage_two) = (storage(), storage());
        unsafe {
            let (mut one, mut two) = (null_entropy(), null_entropy());
            assert_eq!(made(&mut one, &storage_one, &calls(&first)), Z_OK);
            assert_eq!(made(&mut two, &storage_two, &calls(&second)), Z_OK);
            let by_shared = SessionEntropy::Program(EntropyHold::clone(
                &hold_of(zext_entropy_loan(&one)).expect("a live source"),
            ));
            let mut by_own = SessionEntropy::Program(EntropyHold::clone(
                &hold_of(zext_entropy_loan(&two)).expect("a live source"),
            ));
            let (mut drawn, mut owned) = ([0u8; 6], [0u8; 6]);
            assert_eq!(shared.draw(&by_shared, &mut drawn), Ok(()));
            assert_eq!(by_own.try_fill_bytes(&mut owned), Ok(()));
            assert_eq!(drawn, owned, "one stream, whichever draw reads it");
            assert_eq!(first.asked.load(Ordering::SeqCst), 6);
            drop((by_shared, by_own));
            zext_entropy_drop(zext_entropy_move(&mut one));
            zext_entropy_drop(zext_entropy_move(&mut two));
        }
    }

    /// The sessions of these tests run in the simulated world (`crate::sim_world`): on the
    /// program's transport and time base, stepped on the test's thread, every random byte of a
    /// session drawn from the source the test gives it.
    #[cfg(all(
        feature = "app-transport",
        feature = "peer",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "connectivity",
        feature = "time-base"
    ))]
    mod in_the_world {
        use super::*;
        use crate::result::Z_ERR_GENERIC;
        use crate::sim_world::{Node, World};
        use crate::zid::Z_ID_SIZE;
        use std::sync::Arc;

        /// The system's randomness refused on this thread while it stands, as in a world that has
        /// none: every session's draw from it fails.
        struct SystemRefused;

        impl SystemRefused {
            fn now() -> Self {
                SYSTEM_REFUSED.with(|refused| refused.set(true));
                Self
            }
        }

        impl Drop for SystemRefused {
            fn drop(&mut self) {
                SYSTEM_REFUSED.with(|refused| refused.set(false));
            }
        }

        /// Have the next session `world` opens draw from `program`, which the test holds until
        /// that session has gone.
        fn give_next(world: &World, program: &Arc<Program>) {
            let program = Arc::clone(program);
            world.configure_next_open(move |config| {
                // The source lies past the session, in a storage the test never takes back.
                let storage = ProgramStorage::leaked(zext_entropy_storage_size);
                // SAFETY: a null handle of this frame, which the source is made in; the calls,
                // which the library copies, over a program the test holds past the session; and
                // the config the open is about to consume, loaned.
                unsafe {
                    let mut entropy = null_entropy();
                    assert_eq!(made(&mut entropy, storage, &calls(&program)), Z_OK);
                    assert_eq!(
                        zext_config_set_entropy(config, zext_entropy_loan(&entropy)),
                        Z_OK
                    );
                    zext_entropy_drop(zext_entropy_move(&mut entropy));
                }
            });
        }

        /// The zid of a session of the world.
        fn zid_of(node: &Node) -> [u8; Z_ID_SIZE] {
            // SAFETY: a session of the world's, whose handle stands while the test holds the node.
            unsafe { crate::zid::z_info_zid(crate::z_session_loan(node.place())).id }
        }

        /// The zid of the listening session of a world, opened from a config given a source the
        /// program seeded with `seed`, and the fills and bytes that source gave by its open.
        fn seeded_open(seed: u64) -> ([u8; Z_ID_SIZE], usize, usize) {
            let program = Arc::new(Program::seeded(seed));
            let world = World::new();
            give_next(&world, &program);
            let listening = world.listening();
            let opened = (
                zid_of(&listening),
                program.fills.load(Ordering::SeqCst),
                program.asked.load(Ordering::SeqCst),
            );
            world.end([listening]);
            opened
        }

        /// Sessions stepped by the application on a time base and an entropy of the program's
        /// alone open, dial and bring their link up in a world whose system refuses its
        /// randomness, every random byte drawn from the program's sources. CONTROL: in the same
        /// world a session given no source of the program's draws from the system and its open
        /// is refused. Turned red by a session whose draws go to the system whatever the config
        /// names (`session_entropy` taking the host's), or a draw of the session's that passes by
        /// its source.
        #[test]
        fn a_world_with_no_system_randomness_runs_on_the_programs_entropy() {
            fn faces_up(node: &Node) -> usize {
                // SAFETY: a session of the world's, whose handle stands while the test holds the
                // node.
                unsafe { crate::session::session_handle(crate::z_session_loan(node.place())) }
                    .map_or(0, |handle| crate::session::engine_held(handle).faces_up())
            }

            let _refused = SystemRefused::now();
            let world = World::new();
            world.on_program_entropy(0x5eed_0fa1);
            let listening = world.listening();
            let driven = world.driven();
            world.turns_until("the driven session's link to come up", || {
                faces_up(&driven) == 1
            });
            assert!(
                world.program_draws() > 0,
                "the sessions drew from the program's entropy"
            );
            world.end([driven, listening]);

            let control = World::new();
            assert!(
                control.try_listening().is_err(),
                "CONTROL: a session given no source draws from the system, which refused"
            );
            control.end([]);
        }

        /// Two sessions opened from configs given sources the program seeded alike draw the same
        /// bytes in the same calls and take the same zid, which a third, seeded apart, does not.
        /// CONTROL: a session given no source opens on the system's generator and takes a zid of
        /// its own. Turned red by a draw of the session's that reads the system's generator where
        /// the config named a source (the zids then differ).
        #[test]
        fn two_sessions_seeded_alike_draw_alike_and_one_given_none_draws_from_the_system() {
            let first = seeded_open(0x9e37_79b9_7f4a_7c15);
            let second = seeded_open(0x9e37_79b9_7f4a_7c15);
            let apart = seeded_open(0x2545_f491_4f6c_dd1d);
            assert!(first.1 > 0, "the session drew from the program's source");
            assert_eq!(first, second, "seeded alike, drawn alike");
            assert_ne!(first.0, apart.0, "seeded apart, another zid");

            let world = World::new();
            let listening = world.listening();
            let zid = zid_of(&listening);
            world.end([listening]);
            assert_ne!(zid, first.0, "CONTROL: the system's generator");
            assert_ne!(zid, [0u8; Z_ID_SIZE]);
        }

        /// A session whose config names a source that gives nothing is refused at its open, told so,
        /// and never falls back to the system's generator. Turned red by an open that draws its zid
        /// elsewhere when the program's source refuses, or that states no cause.
        #[test]
        fn an_open_whose_source_gives_nothing_is_refused() {
            let program = Arc::new(Program {
                refuses: true,
                ..Program::default()
            });
            let world = World::new();
            give_next(&world, &program);
            let refused = world.try_listening().err();
            assert_eq!(refused, Some(Z_ERR_GENERIC));
            #[cfg(feature = "call-cause")]
            {
                use crate::call_cause::{last, Why};
                let why = Why::of(wz_session_core::link::LinkCauseKind::NoEntropy);
                assert_eq!((last().result, last().why), (Z_ERR_GENERIC, why));
            }
            assert!(
                program.fills.load(Ordering::SeqCst) > 0,
                "the program was asked"
            );
            world.end([]);
        }
    }
}
