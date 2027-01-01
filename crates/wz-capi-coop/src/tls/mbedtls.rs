// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `tls/` link's channel on a host by `wz-tls-mbedtls` (step T4 of L6 in
//! `docs/capi-pico-on-coop-engine.md`).
//!
//! What the channel was built for is an image: the library starts once on a static arena, an
//! identity and the roots are made once and lent for the program, and the time a chain's dates
//! are held to is the caller's. A host program that opens sessions over its life has none of
//! those fixed, so this module is where they are settled:
//!
//! - The library is started on the first use, on memory the program placed for it
//!   ([`place_arena`]) or else on a block of its own ([`HOST_ROOM`]).
//! - An identity or a pre-shared key is made once for the sessions open with it and wiped with
//!   the last of them ([`OpenMaterial`]); a set of roots, which is no secret, is made once for each
//!   distinct PEM and lent for the program.
//! - The time of each dial and of each accept is stated to the roots first
//!   ([`Trust::set_now`]), so a certificate that lapsed while the program ran is refused at the
//!   next handshake and not accepted for as long as the program lives.

use core::ffi::CStr;
use core::fmt;
use core::num::NonZeroUsize;
use core::ptr::NonNull;

use alloc::ffi::CString;
#[cfg(any(not(any(unix, windows)), test))]
use alloc::vec;
use alloc::vec::Vec;

use crate::arena::AnyMemory;
#[cfg(any(unix, windows))]
use crate::arena::{ArenaMemory, HostPages};
use core::alloc::Layout;
use wz_heap::late_commit::CommitDoor;
use wz_heap::Block;
use wz_platform::os::Mutex;
use wz_platform::secret_bytes::{SecretBytes, WipedBytes};
#[cfg(feature = "link-tls-psk")]
use wz_platform::tls_material::TlsPsk;
use wz_session_core::bounded::heap_copy;
use wz_session_core::caps;
use wz_tls_mbedtls::channel::{self, Identity, TlsError, Trust};
#[cfg(feature = "link-tls-psk")]
use wz_tls_mbedtls::channel::{Psk, PskVersions};
use wz_tls_mbedtls::refusal::Unread;
use wz_tls_mbedtls::stream::{ChainTrust, Keepable, Keeps, MbedPolicy};

use super::shared::{OpenMaterial, OpenValue};
use super::{HostChannel, HostTlsError, PemFault};

/// The bytes a program's own memory is asked for the library's arena ([`ArenaSource::Asked`]), and the
/// least the library's own block holds ([`HOST_ROOM`]). A held session takes about 36 KB of the
/// arena ([`channel::arena_peak`] measures it), its receive and its send buffer 16 KB each, so this
/// has room for about 114 of them, both ends of a session in one process counting as two.
pub const HOST_ARENA: usize = 4 << 20;

/// What an arena keeps for each session: what one takes while its handshake verifies a chain, held by
/// `wz-tls-mbedtls/tests/chain_trust.rs`, and the heads and rounding of its blocks, so that the
/// sessions of an arena may all be in their handshake at once.
const SESSION_ROOM: usize = 48 << 10;

/// What an arena keeps beside its sessions: the library's start, and the certificates and keys the
/// configs of a program state.
const START_ROOM: usize = 64 << 10;

/// The bytes of an arena that holds `sessions` sessions at once, wherever it starts, and the material
/// they are made of ([`START_ROOM`]); `None` past the address space.
pub const fn arena_for(sessions: usize) -> Option<usize> {
    match sessions.checked_mul(SESSION_ROOM) {
        Some(bytes) => bytes.checked_add(START_ROOM),
        None => None,
    }
}

/// The bytes of the library's own block on a host, where the program placed no memory: room for a
/// session on each link a session of this build admits at once, its dial's among them (`MAX_FACES`,
/// `MAX_ACCEPT_PENDING`), so that a link its limits admit is not refused for the channel's memory. The
/// sessions of a process share it. The library's store of keys, four to a session, takes its slots
/// from the arena as well (`wz-tls-mbedtls`'s `wz_tls_crypto_config.h`), so the arena is the one
/// bound on sessions: a handshake it has no room for is dropped and the peer sees a close.
///
/// They are addresses. A page of them is the process's memory once the library's allocations reach
/// it ([`channel::start_reserved`]), and an allocation takes one never used only where no block given
/// back holds it, so what a program holds goes by the sessions it has, not by this size.
pub const HOST_ROOM: usize = {
    let links = caps::MAX_FACES
        .saturating_add(caps::MAX_ACCEPT_PENDING)
        .saturating_add(1);
    // No more than an address space of 32 bits has beside a program, whatever a build states.
    const MOST: usize = 1 << 30;
    match arena_for(links) {
        Some(bytes) if bytes < HOST_ARENA => HOST_ARENA,
        Some(bytes) if bytes <= MOST => bytes,
        _ => MOST,
    }
};

/// A value the library made and the program keeps, lent for the program's life.
///
/// SAFETY of the marker traits: the library's state is process-wide and it keeps no lock of its
/// own; this module is only built with `wz-tls-mbedtls/host-lock`, which puts one mutex around
/// every call into it, so reaching a value from two threads is two calls that never overlap.
struct Kept<T>(T);

unsafe impl<T> Send for Kept<T> {}
unsafe impl<T> Sync for Kept<T> {}

/// Why memory for the library's arena was not taken or not given back
/// ([`place_arena`], [`release_arena`], [`provide_arena`]). Each is a call the arena's state cannot take; none
/// changes the state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArenaRefused {
    /// The library has started: on memory it keeps for the process (Mbed TLS's allocator is
    /// process-wide and the identities and roots made from it are lent for the program), or for
    /// a place, on memory a place can no longer change.
    Started,
    /// A place while memory is placed: one placed block is given back by one release, so a place
    /// never drops a block the program has not been told is its own again.
    Placed,
    /// A release with no memory placed, which gives nothing back.
    NothingPlaced,
}

/// The memory a program gives the arena.
#[derive(Clone, Copy)]
pub enum ArenaSource {
    /// The `len` bytes at `base`, whole.
    Region {
        /// The first byte.
        base: NonNull<u8>,
        /// How many bytes.
        len: NonZeroUsize,
    },
    /// A memory asked for [`HOST_ARENA`] bytes at the start.
    Asked(AnyMemory),
}

// SAFETY: a region is the program's to hand over (`place_arena`'s contract) and is reached only
// under the arena's lock, by the one start that hands it to the library; a memory is `Sync`.
unsafe impl Send for ArenaSource {}

/// What a start asks of a memory ([`ArenaSource::Asked`]).
const ASKED: Layout = match Layout::from_size_align(HOST_ARENA, 16) {
    Ok(layout) => layout,
    // Never taken: the assertion below stops the build that would take it.
    Err(_) => Layout::new::<u8>(),
};

// The arena's size is a layout, or the build does not compile.
const _: () = assert!(
    Layout::from_size_align(HOST_ARENA, 16).is_ok(),
    "the arena's size and alignment are a layout"
);

/// What became of memory placed before the start.
#[derive(Clone, Copy)]
enum AtStart {
    /// None was placed, or a release after the start gave it back.
    Nothing,
    /// The library took it, and holds it for the process.
    Kept,
    /// The library did not take it (the program had started the library itself); a release gives
    /// it back.
    Left,
}

/// Where the library starts, and whether it has. Its tag is a byte of its own, zero for nothing
/// placed, so the process's one is zero before it starts, and a library's file holds none of it.
#[repr(u8)]
enum ArenaState {
    /// Nothing placed: the first start takes a block of the library's own ([`own_block`]).
    Own,
    /// The program's memory, the program's again when a release gives it back before the start.
    Placed(ArenaSource),
    /// Started (or refused to start), once for the process.
    Started {
        result: Result<(), TlsError>,
        placed: AtStart,
    },
}

/// The arena the library starts on, settled once for the process: memory the program placed
/// before the first start, or a block of the library's own.
struct Arena {
    state: Mutex<ArenaState>,
    /// The library's own block a start took and its bytes, null for none: given back as the
    /// library's image is unloaded ([`Self::let_go`]), which only Windows tells a library.
    #[cfg(any(windows, test))]
    own: core::sync::atomic::AtomicPtr<u8>,
    #[cfg(any(windows, test))]
    own_bytes: core::sync::atomic::AtomicUsize,
}

/// The memory a start hands the library: the `bytes` bytes at `base`, every one zero where `zeroed`
/// says so, or addresses whose pages `door` commits.
#[derive(Clone, Copy)]
struct Given {
    base: NonNull<u8>,
    bytes: usize,
    zeroed: bool,
    door: Option<CommitDoor>,
}

/// The library's own block: [`HOST_ROOM`] bytes of the addresses of `memory`, or as many halvings
/// fewer as leave a run of them it has, [`HOST_ARENA`] at the least; `None` where it has not those.
#[cfg(any(unix, windows))]
fn own_block(memory: &impl ArenaMemory) -> Option<Given> {
    let mut bytes = HOST_ROOM;
    loop {
        let layout = own_layout(bytes);
        if let Some((base, door)) = memory.reserve_late(layout) {
            return Some(Given {
                base,
                bytes: layout.size(),
                zeroed: memory.reserves_zeroed(),
                door,
            });
        }
        if bytes <= HOST_ARENA {
            return None;
        }
        bytes = (bytes / 2).max(HOST_ARENA);
    }
}

/// The layout of an own block of `bytes` bytes, in whole granules.
#[cfg(any(unix, windows))]
fn own_layout(bytes: usize) -> Layout {
    Layout::from_size_align(bytes & !15, 16).unwrap_or(ASKED)
}

/// Give back the own block of `bytes` bytes at `base`.
///
/// # Safety
/// [`own_block`] made it of the host's pages, it is given back once, and nothing uses it after.
#[cfg(any(unix, windows))]
unsafe fn give_back(base: NonNull<u8>, bytes: usize) {
    // SAFETY: the caller's.
    unsafe { HostPages.release(base, own_layout(bytes)) };
}

impl Arena {
    const fn new() -> Self {
        Self {
            state: Mutex::new(ArenaState::Own),
            #[cfg(any(windows, test))]
            own: core::sync::atomic::AtomicPtr::new(core::ptr::null_mut()),
            #[cfg(any(windows, test))]
            own_bytes: core::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Give back the block of the library's own it started on. Memory a program placed or provides
    /// functions for stays with the library: a region is the program's own already, and its
    /// functions are not called while an image is unloaded, under the loader's lock.
    ///
    /// # Safety
    /// The library is not called after, nor is anything it made read.
    #[cfg(any(windows, test))]
    unsafe fn let_go(&self) {
        let block = self
            .own
            .swap(core::ptr::null_mut(), core::sync::atomic::Ordering::AcqRel);
        if let Some(block) = NonNull::new(block) {
            let bytes = self.own_bytes.load(core::sync::atomic::Ordering::Relaxed);
            // SAFETY: the block `started` took, taken from here once; nothing reads it after (the
            // caller's contract).
            unsafe { give_back(block, bytes) };
        }
    }

    /// Give the arena `source` in place of what it holds, or nothing: the library's own block again.
    /// A started library takes none, and gives back only what it left unused.
    fn provide(&self, source: Option<ArenaSource>) -> Result<(), ArenaRefused> {
        let mut state = self.state.lock();
        match (&mut *state, source) {
            (
                ArenaState::Started {
                    placed: AtStart::Kept,
                    ..
                },
                _,
            )
            | (ArenaState::Started { .. }, Some(_)) => return Err(ArenaRefused::Started),
            (ArenaState::Started { placed, .. }, None) => *placed = AtStart::Nothing,
            (held, Some(source)) => *held = ArenaState::Placed(source),
            (held, None) => *held = ArenaState::Own,
        }
        Ok(())
    }

    fn place(&self, placed: ArenaSource) -> Result<(), ArenaRefused> {
        let mut state = self.state.lock();
        match *state {
            ArenaState::Started { .. } => Err(ArenaRefused::Started),
            ArenaState::Placed(_) => Err(ArenaRefused::Placed),
            ArenaState::Own => {
                *state = ArenaState::Placed(placed);
                Ok(())
            }
        }
    }

    fn release(&self) -> Result<(), ArenaRefused> {
        let mut state = self.state.lock();
        match *state {
            ArenaState::Own
            | ArenaState::Started {
                placed: AtStart::Nothing,
                ..
            } => Err(ArenaRefused::NothingPlaced),
            ArenaState::Started {
                placed: AtStart::Kept,
                ..
            } => Err(ArenaRefused::Started),
            ArenaState::Started { ref mut placed, .. } => {
                *placed = AtStart::Nothing;
                Ok(())
            }
            ArenaState::Placed(_) => {
                *state = ArenaState::Own;
                Ok(())
            }
        }
    }

    /// Start the library through `start` on the placed memory, or on a block of its own with none
    /// placed, once; later calls answer the first start's result. A memory with no block to give is a
    /// start not made ([`TlsError::OutOfMemory`]), and the next call asks it again. A library the
    /// program started itself (`State`) is used as it is, and leaves placed memory unused, for a
    /// release to give back.
    fn started(&self, start: impl FnOnce(Given) -> Result<(), TlsError>) -> Result<(), TlsError> {
        let mut state = self.state.lock();
        if let ArenaState::Started { result, .. } = *state {
            return result;
        }
        let source = match *state {
            ArenaState::Placed(source) => Some(source),
            _ => None,
        };
        // A block asked of a memory, handed back when the library does not take it.
        let mut asked = None;
        let placed = source.is_some();
        let given = match source {
            // A region is the program's, which says nothing of its bytes.
            Some(ArenaSource::Region { base, len }) => Given {
                base,
                bytes: len.get(),
                zeroed: false,
                door: None,
            },
            Some(ArenaSource::Asked(memory)) => {
                let block = memory.reserve(ASKED).ok_or(TlsError::OutOfMemory)?;
                asked = Some((memory, block));
                Given {
                    base: block,
                    bytes: ASKED.size(),
                    zeroed: memory.reserves_zeroed(),
                    door: None,
                }
            }
            #[cfg(any(unix, windows))]
            None => own_block(&HostPages).ok_or(TlsError::OutOfMemory)?,
            #[cfg(not(any(unix, windows)))]
            None => Given {
                base: NonNull::from(vec![0u8; HOST_ARENA].leak()).cast(),
                bytes: HOST_ARENA,
                zeroed: true,
                door: None,
            },
        };
        let started = start(given);
        match (started, asked) {
            // SAFETY: the block the memory gave for the layout, which the library did not take,
            // given back once.
            (Err(TlsError::State), Some((memory, block))) => unsafe {
                memory.release(block, ASKED)
            },
            #[cfg(any(unix, windows))]
            // SAFETY: the library's own block, which it did not take, given back once.
            (Err(TlsError::State), None) if !placed => unsafe {
                give_back(given.base, given.bytes)
            },
            #[cfg(any(windows, test))]
            (_, None) if !placed => {
                use core::sync::atomic::Ordering;
                self.own_bytes.store(given.bytes, Ordering::Relaxed);
                self.own.store(given.base.as_ptr(), Ordering::Release);
            }
            _ => {}
        }
        let (result, placed) = match (started, placed) {
            (Err(TlsError::State), true) => (Ok(()), AtStart::Left),
            (Err(TlsError::State), false) => (Ok(()), AtStart::Nothing),
            (other, true) => (other, AtStart::Kept),
            (other, false) => (other, AtStart::Nothing),
        };
        *state = ArenaState::Started { result, placed };
        result
    }
}

static ARENA: Arena = Arena::new();

/// A set of roots made, beside the PEM it was made of: a block leaked for as long as the library runs.
type RootsMade = (Vec<u8>, Kept<NonNull<Trust>>);

/// The roots made, one entry for each distinct bundle. None until the first, so the library's file
/// holds none of its bytes.
static ROOTS: Mutex<Option<Block<Vec<RootsMade>>>> = Mutex::new(None);

/// Give back the roots made and the block of the library's own it started on, as the library's image is
/// unloaded.
///
/// # Safety
/// The image is being unloaded, and no session is open.
#[cfg(windows)]
pub(crate) unsafe fn let_go_at_unload() {
    let mut made = ROOTS.lock().take();
    for (_, roots) in made.iter_mut().flat_map(|made| made.drain(..)) {
        // SAFETY: the block `MbedTls::roots` leaked, dropped once, before the arena its values lie
        // in goes; no session reads it (the caller's contract).
        drop(unsafe { Block::from_raw(roots.0) });
    }
    // SAFETY: the caller's contract, and the roots are dropped.
    unsafe { ARENA.let_go() };
}

/// Hand the library the `len` bytes at `base` for its arena: the first start of the process
/// takes them in place of a block of the library's own, and holds them for the process.
/// [`ArenaRefused::Placed`] while memory is placed (a release gives it back first), and
/// [`ArenaRefused::Started`] once the library has started; nothing is taken then.
///
/// # Safety
/// The `len` bytes at `base` are writable, and the program neither reads nor writes them, nor
/// frees them, until [`release_arena`] gives them back; once the library has started on them,
/// never again.
pub unsafe fn place_arena(base: NonNull<u8>, len: NonZeroUsize) -> Result<(), ArenaRefused> {
    ARENA.place(ArenaSource::Region { base, len })
}

/// Give the library's arena `source` in place of the memory it holds, or with `None` a block of
/// the library's own again: [`place_arena`] and [`release_arena`] as one call, which replaces what was given
/// and may be repeated. [`ArenaRefused::Started`] once the library has started, unless it left
/// what it was given unused and `None` takes it back.
///
/// # Safety
/// A region is as [`place_arena`] asks of one.
pub unsafe fn provide_arena(source: Option<ArenaSource>) -> Result<(), ArenaRefused> {
    ARENA.provide(source)
}

/// Give placed memory back while the library has not started on it, so that the first start
/// takes a block of its own; also after a start the program made itself, which left it unused.
/// [`ArenaRefused::NothingPlaced`] with no memory placed, [`ArenaRefused::Started`] when the
/// library started on the placed memory, which it keeps.
pub fn release_arena() -> Result<(), ArenaRefused> {
    ARENA.release()
}

/// A certificate of a session's own material the library is built without an algorithm of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnreadMaterial {
    /// Whether it is of the roots, or of the chain this end presents.
    pub of_roots: bool,
    /// Which one, and its algorithm.
    pub unread: Unread,
}

impl fmt::Display for UnreadMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let whose = if self.of_roots {
            "the roots a peer is held to"
        } else {
            "the chain this end presents"
        };
        write!(f, "{whose}: {}", self.unread)
    }
}

/// Why material of a session makes no channel of the library's.
type Refused = HostTlsError<TlsError, UnreadMaterial>;

/// The refusal of the certificates `pem`, which the library refused with `error`: the algorithm it
/// is built without where one of them is why, or the library's own.
#[cold]
fn unread_or(error: TlsError, pem: &CStr, of_roots: bool) -> Refused {
    match Unread::of_pem(pem) {
        Some(unread) => HostTlsError::Material(UnreadMaterial { of_roots, unread }),
        None => HostTlsError::Tls(error),
    }
}

fn c_string(pem: &[u8]) -> Result<CString, Refused> {
    // With room for the NUL, which the string is ended by where its bytes lie.
    let mut text = Vec::new();
    text.try_reserve_exact(pem.len().saturating_add(1))
        .map_err(|_| Refused::NoMemory)?;
    text.extend_from_slice(pem);
    CString::new(text).map_err(|_| NUL_IN_PEM)
}

/// Why a PEM the library is to read as a C string is refused.
const NUL_IN_PEM: Refused = HostTlsError::Config("a PEM holds a NUL byte");

/// Why an identity whose chain no handshake could present is refused.
const LONG_CHAIN: Refused = HostTlsError::Config(
    "the certificate chain this end presents is longer than one message of the handshake",
);

/// The identity of the PEM `chain` and `key`. The library reads the key with its NUL, so it is
/// handed a copy, wiped once it is read.
fn identity_of(chain: &[u8], key: &SecretBytes) -> Result<Identity, Refused> {
    let mut text = WipedBytes::default();
    text.try_reserve_exact(key.len().saturating_add(1))
        .map_err(|_| Refused::NoMemory)?;
    text.extend_from_slice(key);
    text.push(0);
    let key = CStr::from_bytes_with_nul(&text).map_err(|_| NUL_IN_PEM)?;
    let chain = c_string(chain)?;
    Identity::from_pem(&chain, key).map_err(|refused| match refused {
        TlsError::ChainTooLong => LONG_CHAIN,
        other => unread_or(other, &chain, false),
    })
}

/// The certificates of the PEM `pem`, the roots' or the chain this end presents, read and let go.
fn certificates_read(pem: &[u8], of_roots: bool) -> Result<(), Refused> {
    let text = c_string(pem)?;
    let read = Trust::roots(&text, None).map(drop);
    read.map_err(|refused| unread_or(refused, &text, of_roots))
}

/// `fault` of a PEM the library `refused`, but where it refused for a reason no PEM is at fault for.
fn fault_of(fault: PemFault, refused: Refused) -> Option<(PemFault, Refused)> {
    let of_library = matches!(
        refused,
        HostTlsError::Tls(TlsError::OutOfMemory | TlsError::State) | HostTlsError::NoMemory
    );
    (!of_library).then_some((fault, refused))
}

/// The wall clock in seconds since the Unix epoch, which every certificate of a chain is held
/// to; `None` for a clock set before the epoch, for which no date is a verdict. The host's own
/// call (`wz_host_sync::wall_clock`: `CLOCK_REALTIME`, or Windows' precise system time), so the
/// library reads the date without `std`, as it takes its locks and threads.
fn unix_now() -> Option<i64> {
    let (secs, _) = wz_host_sync::wall_clock()?;
    i64::try_from(secs).ok()
}

/// A session's values shared with the open sessions of the same material ([`OpenMaterial`]).
pub enum OfMaterial {}

// SAFETY: the value lies in a block its holders' count keeps, and is reached by shared borrows alone.
unsafe impl Keeps for OfMaterial {
    type In<T: Keepable> = OpenValue<T>;

    fn value<T: Keepable>(kept: &OpenValue<T>) -> &T {
        kept.as_ref()
    }
}

/// The channel of Mbed TLS: its library started on its arena, its identities and roots made once
/// for each distinct PEM, and the time of each dial and accept stated to the roots.
pub struct MbedTls;

impl HostChannel for MbedTls {
    type Error = TlsError;
    type Material = UnreadMaterial;
    type Identity = OpenValue<Identity>;
    type Roots = Trust;
    type Policy = MbedPolicy<OfMaterial>;

    fn start() -> Result<(), TlsError> {
        ARENA.started(|given| {
            if let Some(door) = given.door {
                // SAFETY: the library's own block (`own_block`), whose memory's door this is: pages
                // of the host, which it keeps, or gives back where the library did not take it.
                return unsafe { channel::start_reserved(given.base, given.bytes, door) };
            }
            // SAFETY: the bytes `started` was handed for the library alone: a region the program gave
            // until a release, which can no longer come once the library is started on it, or a
            // block given back only where the library did not take it.
            let arena =
                unsafe { core::slice::from_raw_parts_mut(given.base.as_ptr(), given.bytes) };
            if given.zeroed {
                // SAFETY: `started` says so of a block of a memory whose blocks are
                // (`ArenaMemory::reserves_zeroed`), not written since.
                unsafe { channel::start_zeroed(arena) }
            } else {
                channel::start(arena)
            }
        })
    }

    fn identity(chain: &[u8], key: &SecretBytes) -> Result<OpenValue<Identity>, Refused> {
        static OPEN: OpenMaterial<Identity> = OpenMaterial::new();
        OPEN.of(chain, key, || identity_of(chain, key))
    }

    /// The roots made from `roots` (PEM), made once for each distinct bundle.
    fn roots(roots: &[u8]) -> Result<&'static Trust, Refused> {
        let mut made = ROOTS.lock();
        let made = match &mut *made {
            Some(made) => made,
            none => none.insert(Block::try_new(Vec::new()).map_err(|_| Refused::NoMemory)?),
        };
        let held = made
            .iter()
            .find(|(r, _)| r == roots)
            .map(|(_, kept)| kept.0);
        let kept = match held {
            Some(kept) => kept,
            None => {
                made.try_reserve(1).map_err(|_| Refused::NoMemory)?;
                let pem = heap_copy(roots).ok_or(Refused::NoMemory)?;
                let text = c_string(roots)?;
                let made_now = Trust::roots(&text, unix_now())
                    .map_err(|refused| unread_or(refused, &text, true))?;
                let made_now = Block::try_new(made_now).map_err(|_| Refused::NoMemory)?;
                let kept = Block::into_raw(made_now);
                made.push((pem, Kept(kept)));
                kept
            }
        };
        // SAFETY: a block leaked above, which goes only as the library's image does, with no code of
        // it left to run (`let_go_at_unload`).
        Ok(unsafe { kept.as_ref() })
    }

    /// The library refuses a bundle of no certificate whatever its caller does.
    fn roots_fault(roots: &[u8], _refuses_empty: bool) -> Option<(PemFault, Refused)> {
        let refused = certificates_read(roots, true).err()?;
        fault_of(PemFault::NoCertificate, refused)
    }

    // The chain is read apart first, so what is refused after it is the key or the two together.
    fn pair_fault(chain: &[u8], key: &SecretBytes) -> Option<(PemFault, Refused)> {
        if let Err(refused) = certificates_read(chain, false) {
            return fault_of(PemFault::NoCertificate, refused);
        }
        let refused = identity_of(chain, key).err()?;
        let fault = match refused {
            LONG_CHAIN => PemFault::Unpresentable,
            HostTlsError::Tls(error) if error.is_unpaired() => PemFault::NotAPair,
            _ => PemFault::NoKey,
        };
        fault_of(fault, refused)
    }

    /// None: a host's Mbed TLS dial trusts only the roots its config names.
    fn public_roots() -> Result<Option<&'static Trust>, Refused> {
        Ok(None)
    }

    fn chain(
        identity: Option<OpenValue<Identity>>,
        roots: Option<&'static Trust>,
        mutual: bool,
        verify_name: bool,
    ) -> Result<MbedPolicy<OfMaterial>, Refused> {
        Ok(MbedPolicy::chain_held(ChainTrust {
            identity,
            roots,
            mutual,
            verify_name,
        }))
    }

    /// The policy of the pre-shared key `stated`. The key made is one whatever versions the links
    /// of it take, which each link's policy states of its own.
    #[cfg(feature = "link-tls-psk")]
    fn psk(stated: &TlsPsk) -> Result<MbedPolicy<OfMaterial>, Refused> {
        static OPEN: OpenMaterial<Psk> = OpenMaterial::new();
        let versions = match stated.takes_tls12 {
            false => PskVersions::Tls13,
            #[cfg(feature = "link-tls-psk-legacy-suite")]
            true => PskVersions::FromTls12,
            #[cfg(not(feature = "link-tls-psk-legacy-suite"))]
            true => {
                return Err(HostTlsError::Config(
                    "this build has no exchange of a pre-shared key on TLS 1.2",
                ))
            }
        };
        let made = OPEN.of(&stated.identity, &stated.key, || {
            Ok(Psk::new(&stated.key, &stated.identity)?)
        })?;
        Ok(MbedPolicy::psk_held(made, versions))
    }

    /// The roots are told the time of each dial and accept, so a chain that lapsed while the
    /// program ran is refused at its next handshake.
    fn state_the_time(roots: &'static Trust) {
        roots.set_now(unix_now());
    }

    /// An arena or a key store with no room is `TLS_DROP_NO_ROOM`: both reach the channel as
    /// `OutOfMemory` (measured, `wz-tls-mbedtls/tests/arena_exhaustion.rs`; the store's slots are
    /// the arena's, and the channel asks the store, because Mbed TLS reports a store with no slot
    /// as its generic handshake failure).
    #[cfg(feature = "event-ring")]
    fn drop_reason(error: TlsError) -> (u64, u32) {
        use wz_node_time::observation::events::{TLS_DROP_NO_ROOM, TLS_DROP_OTHER};

        match error {
            TlsError::OutOfMemory => (TLS_DROP_NO_ROOM, 0),
            TlsError::Code(code) => (TLS_DROP_OTHER, code as u32),
            _ => (TLS_DROP_OTHER, 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;

    use super::*;

    /// A key the material holds fits the buffers the channel holds it in, and no larger key does:
    /// the bounds the config's reading refuses past are the channel's own. Turned red by either
    /// bound moved on one side alone.
    #[cfg(feature = "link-tls-psk")]
    #[test]
    fn a_pre_shared_key_the_material_holds_fits_the_channels_buffers() {
        assert_eq!(TlsPsk::KEY_MAX, channel::PSK_KEY_MAX);
        assert_eq!(TlsPsk::IDENTITY_MAX, channel::PSK_IDENTITY_MAX);
    }

    /// The state the process's arena starts in has a tag of zero, so the arena takes no bytes of a
    /// library's file. Turned red by a state declared before it, or by a tag the compiler chooses.
    #[test]
    fn the_arena_starts_with_a_tag_of_zero() {
        let state = ArenaState::Own;
        // SAFETY: the state is `repr(u8)`, so its first byte is its tag, which is always written.
        let tag = unsafe { NonNull::from(&state).cast::<u8>().read() };
        assert_eq!(tag, 0);
    }

    /// Memory a test places, leaked so that a start on it may keep it.
    fn placed(len: usize) -> ArenaSource {
        let bytes: &'static mut [u8] = vec![0u8; len].leak();
        ArenaSource::Region {
            base: NonNull::from(bytes).cast::<u8>(),
            len: NonZeroUsize::new(len).expect("bytes"),
        }
    }

    /// Where a region starts.
    fn address(source: ArenaSource) -> usize {
        match source {
            ArenaSource::Region { base, .. } => base.as_ptr() as usize,
            ArenaSource::Asked(_) => panic!("a region"),
        }
    }

    /// A memory of the test's that counts the blocks out, and has none to give while `dry`.
    struct Asked {
        out: core::sync::atomic::AtomicIsize,
        dry: core::sync::atomic::AtomicBool,
    }

    impl ArenaMemory for Asked {
        fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
            use core::sync::atomic::Ordering;
            if self.dry.load(Ordering::SeqCst) {
                return None;
            }
            self.out.fetch_add(1, Ordering::SeqCst);
            crate::arena::AllocatorMemory.reserve(layout)
        }

        unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
            self.out.fetch_sub(1, core::sync::atomic::Ordering::SeqCst);
            // SAFETY: the caller's contract, handed on to the allocator that reserved it.
            unsafe { crate::arena::AllocatorMemory.release(base, layout) }
        }
    }

    fn asked(dry: bool) -> &'static Asked {
        alloc::boxed::Box::leak(alloc::boxed::Box::new(Asked {
            out: core::sync::atomic::AtomicIsize::new(0),
            dry: core::sync::atomic::AtomicBool::new(dry),
        }))
    }

    /// A memory given to the arena is asked for [`HOST_ARENA`] bytes at the start: one with
    /// none to give leaves the library not started, to be asked again, the block of one that has is
    /// kept, and one the library did not take is handed back. Turned red by a start that remembers
    /// the refusal, or that keeps a block the library left.
    #[test]
    fn a_memory_given_to_the_arena_is_asked_at_the_start() {
        use core::sync::atomic::Ordering;
        let arena = Arena::new();
        let memory = asked(true);
        assert_eq!(
            arena.provide(Some(ArenaSource::Asked(AnyMemory::of(memory)))),
            Ok(())
        );
        let seen = Cell::new(None);
        assert_eq!(
            arena.started(recording(&seen, Ok(()))),
            Err(TlsError::OutOfMemory)
        );
        assert_eq!(seen.get(), None, "nothing to start on");
        memory.dry.store(false, Ordering::SeqCst);
        assert_eq!(arena.started(recording(&seen, Ok(()))), Ok(()));
        assert_eq!(seen.get().map(|(_, len)| len), Some(HOST_ARENA));
        assert_eq!(memory.out.load(Ordering::SeqCst), 1, "kept");
        assert_eq!(arena.provide(None), Err(ArenaRefused::Started));

        let left = Arena::new();
        let memory = asked(false);
        assert_eq!(
            left.provide(Some(ArenaSource::Asked(AnyMemory::of(memory)))),
            Ok(())
        );
        let own = left.started(recording(&Cell::new(None), Err(TlsError::State)));
        assert_eq!(
            own,
            Ok(()),
            "a library the program started is used as it is"
        );
        assert_eq!(memory.out.load(Ordering::SeqCst), 0, "handed back");
        assert_eq!(left.provide(None), Ok(()), "left unused");
    }

    /// What a program gives the arena before the start replaces what it gave before, none is the
    /// library's own block again, each may be repeated, and nothing is given after the start. Turned red
    /// by a provide that holds a program to a release first, as a place does.
    #[test]
    fn memory_provided_replaces_what_was_given_until_the_start() {
        let arena = Arena::new();
        assert_eq!(arena.provide(None), Ok(()), "nothing given");
        assert_eq!(arena.provide(Some(placed(64))), Ok(()));
        let second = placed(128);
        assert_eq!(arena.provide(Some(second)), Ok(()));
        assert_eq!(arena.provide(None), Ok(()));
        assert_eq!(arena.provide(Some(second)), Ok(()));
        let seen = Cell::new(None);
        assert_eq!(arena.started(recording(&seen, Ok(()))), Ok(()));
        assert_eq!(seen.get(), Some((address(second), 128)));
        assert_eq!(arena.provide(Some(second)), Err(ArenaRefused::Started));
        assert_eq!(arena.provide(None), Err(ArenaRefused::Started));
    }

    /// The library is told its memory is zero where it is its own block, or a block of a memory
    /// that says its blocks are, and is told nothing of a program's region or of another memory's.
    /// Turned red by a start that says so of memory a program may have written.
    #[test]
    fn the_library_is_told_which_memory_is_zero() {
        let told = |source: Option<ArenaSource>| {
            let arena = Arena::new();
            assert_eq!(arena.provide(source), Ok(()));
            let said = Cell::new(None);
            let started = arena.started(|given| {
                // SAFETY: the bytes the start was handed, read before anything writes them.
                let bytes = unsafe {
                    core::slice::from_raw_parts(given.base.as_ptr().cast_const(), given.bytes)
                };
                // A page the door has not committed is not memory yet.
                if given.zeroed && given.door.is_none() {
                    assert!(bytes.iter().all(|&byte| byte == 0));
                }
                said.set(Some((given.zeroed, given.door.is_some())));
                Ok(())
            });
            assert_eq!(started, Ok(()));
            said.get()
        };
        assert_eq!(told(None), Some((true, true)), "the library's own block");
        assert_eq!(told(Some(placed(64))), Some((false, false)), "a region");
        let memory = |memory| Some(ArenaSource::Asked(memory));
        assert_eq!(
            told(memory(AnyMemory::of(asked(false)))),
            Some((false, false))
        );
        #[cfg(any(unix, windows))]
        assert_eq!(told(memory(AnyMemory::of(&HostPages))), Some((true, false)));
    }

    /// A start that records the arena it was handed and answers `answer`.
    fn recording(
        seen: &Cell<Option<(usize, usize)>>,
        answer: Result<(), TlsError>,
    ) -> impl FnOnce(Given) -> Result<(), TlsError> + '_ {
        move |given| {
            seen.set(Some((given.base.as_ptr() as usize, given.bytes)));
            answer
        }
    }

    /// The library's own block has room for a session on every link a session of this build admits,
    /// and is no smaller than the memory a program is asked for. Turned red by a block of one size
    /// for every build, which the links of one with many faces fill long before their limit.
    #[test]
    fn the_librarys_own_block_has_room_for_every_link_a_session_admits() {
        let seen = Cell::new(None);
        assert_eq!(Arena::new().started(recording(&seen, Ok(()))), Ok(()));
        let (_, bytes) = seen.get().expect("started");
        assert_eq!(bytes, HOST_ROOM);
        assert!(bytes >= HOST_ARENA);
        // What a held session takes, as [`HOST_ARENA`] says it.
        let held = 36 << 10;
        let links = caps::MAX_FACES + caps::MAX_ACCEPT_PENDING + 1;
        assert!(bytes / held >= links, "{bytes} bytes for {links} links");
    }

    /// The links a session admits each hold a channel's session at once, up to 200 of them, which is
    /// past what [`HOST_ARENA`] bytes hold. Turned red by an arena of that size in a build whose
    /// limits admit so many links.
    #[cfg(all(feature = "push", feature = "listen", feature = "threads"))]
    #[test]
    fn a_session_for_each_link_admitted_is_open_at_once() {
        use wz_runtime_coop::tls_stream::{ChannelPolicy, Role};

        let tls = crate::tests::tls_material();
        let (Some(chain), Some(key)) = (&tls.listen_cert_pem, &tls.listen_key_pem) else {
            panic!("the material listens");
        };
        MbedTls::start().expect("the library starts");
        let identity = MbedTls::identity(chain, key).expect("the material is read");
        let policy = MbedTls::chain(Some(identity), None, false, false).expect("a policy");
        let links = caps::MAX_FACES.min(200);
        let mut open = Vec::new();
        for link in 0..links {
            match policy.open(Role::Server, None) {
                Ok(session) => open.push(session),
                Err(refused) => panic!("link {link} of {links}: {refused:?}"),
            }
        }
    }

    /// A host with no run of addresses so long gives a shorter one, down to [`HOST_ARENA`], and one
    /// without that none. Turned red by a start refused for the first size alone.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_host_short_of_addresses_gives_a_shorter_block() {
        /// The host's pages, no run of them longer than so many bytes.
        struct Short(usize);
        impl ArenaMemory for Short {
            fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
                (layout.size() <= self.0)
                    .then(|| HostPages.reserve(layout))
                    .flatten()
            }

            unsafe fn release(&self, base: NonNull<u8>, layout: Layout) {
                // SAFETY: the caller's contract, handed on.
                unsafe { HostPages.release(base, layout) }
            }
        }
        for longest in [HOST_ROOM, (HOST_ROOM - 16).max(HOST_ARENA), HOST_ARENA] {
            let given = own_block(&Short(longest)).expect("a run of addresses");
            assert!((HOST_ARENA..=longest).contains(&given.bytes));
            assert!(given.bytes > longest / 2, "{} of {longest}", given.bytes);
            // SAFETY: the block of the host's pages just made, which nothing uses.
            unsafe { give_back(given.base, given.bytes) };
        }
        assert!(own_block(&Short(HOST_ARENA - 1)).is_none());
    }

    /// The library starts on the placed memory, which it keeps: a place over it is refused and
    /// leaves it placed, and a place and a release after the start are refused. Turned red by a
    /// start that takes the library's own block over placed memory, or by a place that replaces one.
    #[test]
    fn the_library_starts_on_the_placed_memory_and_keeps_it() {
        let arena = Arena::new();
        let first = placed(64);
        let first_at = address(first);
        assert_eq!(arena.place(first), Ok(()));
        assert_eq!(
            arena.place(placed(128)),
            Err(ArenaRefused::Placed),
            "a place over placed memory"
        );
        let seen = Cell::new(None);
        assert_eq!(arena.started(recording(&seen, Ok(()))), Ok(()));
        assert_eq!(seen.get(), Some((first_at, 64)));
        assert_eq!(arena.place(placed(32)), Err(ArenaRefused::Started));
        assert_eq!(arena.release(), Err(ArenaRefused::Started));
        let again = Cell::new(None);
        assert_eq!(arena.started(recording(&again, Ok(()))), Ok(()));
        assert_eq!(again.get(), None, "the library starts once");
    }

    /// Memory given back before the start is not what the library starts on: its own block
    /// is. A release gives back one place, so a release with nothing placed is refused, before
    /// and after the start. Turned red by a release that leaves the placed memory in place, or
    /// that answers given back with nothing to give.
    #[test]
    fn memory_released_before_the_start_is_the_programs_again() {
        let arena = Arena::new();
        assert_eq!(
            arena.release(),
            Err(ArenaRefused::NothingPlaced),
            "nothing placed"
        );
        let memory = placed(64);
        let memory_at = address(memory);
        assert_eq!(arena.place(memory), Ok(()));
        assert_eq!(arena.release(), Ok(()));
        assert_eq!(
            arena.release(),
            Err(ArenaRefused::NothingPlaced),
            "given back once"
        );
        let again = placed(32);
        assert_eq!(arena.place(again), Ok(()), "placed again once given back");
        assert_eq!(arena.release(), Ok(()));
        let seen = Cell::new(None);
        assert_eq!(arena.started(recording(&seen, Ok(()))), Ok(()));
        let (at, len) = seen.get().expect("started");
        assert_ne!(at, memory_at);
        assert_eq!(len, HOST_ROOM);
        assert_eq!(
            arena.release(),
            Err(ArenaRefused::NothingPlaced),
            "the library started on its own block"
        );
        assert_eq!(arena.place(placed(32)), Err(ArenaRefused::Started));
    }

    /// The block of its own a library started on is given back once as its image goes, and memory a
    /// program placed is not the library's to give. Turned red by a start that keeps no word of the
    /// block, or a give-back of the program's.
    #[test]
    fn the_heaps_block_is_given_back_as_the_library_goes() {
        let held = |arena: &Arena| !arena.own.load(Ordering::Relaxed).is_null();
        use core::sync::atomic::Ordering;
        let on_own = Arena::new();
        assert_eq!(on_own.started(recording(&Cell::new(None), Ok(()))), Ok(()));
        assert!(held(&on_own), "CONTROL: the start took a block of its own");
        // SAFETY: the start was the test's own, which made nothing on the block.
        unsafe { on_own.let_go() };
        assert!(!held(&on_own), "given back");
        let on_placed = Arena::new();
        assert_eq!(on_placed.place(placed(64)), Ok(()));
        assert_eq!(
            on_placed.started(recording(&Cell::new(None), Ok(()))),
            Ok(())
        );
        assert!(!held(&on_placed), "a program's memory is the program's");
    }

    /// A library the program started itself leaves placed memory unused, which one release gives
    /// back, and a start that failed on placed memory keeps it, as the allocator was handed it.
    /// Turned red by a refusal that is not remembered.
    #[test]
    fn a_start_refused_is_answered_again_and_keeps_what_it_took() {
        let by_program = Arena::new();
        assert_eq!(by_program.place(placed(64)), Ok(()));
        let seen = Cell::new(None);
        assert_eq!(
            by_program.started(recording(&seen, Err(TlsError::State))),
            Ok(())
        );
        assert_eq!(by_program.release(), Ok(()));
        assert_eq!(by_program.release(), Err(ArenaRefused::NothingPlaced));
        assert_eq!(by_program.place(placed(32)), Err(ArenaRefused::Started));

        let failed = Arena::new();
        assert_eq!(failed.place(placed(64)), Ok(()));
        let seen = Cell::new(None);
        assert_eq!(
            failed.started(recording(&seen, Err(TlsError::OutOfMemory))),
            Err(TlsError::OutOfMemory)
        );
        assert_eq!(failed.release(), Err(ArenaRefused::Started));
        let again = Cell::new(None);
        assert_eq!(
            failed.started(recording(&again, Ok(()))),
            Err(TlsError::OutOfMemory)
        );
        assert_eq!(again.get(), None);
    }
}
