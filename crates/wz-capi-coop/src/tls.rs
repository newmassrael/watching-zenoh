// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `tls/` link of the cooperative engine on a host (step T4 of L6 in
//! `docs/capi-pico-on-coop-engine.md`): the secure channel `wz-tls-mbedtls` runs, made from the
//! PEM material a C ABI's config resolved ([`CapiTlsConfig`]) and handed to a stack as its
//! `tls/` dial.
//!
//! What the channel was built for is an image: the library starts once on a static arena, an
//! identity and the roots are made once and lent for the program, and the time a chain's dates
//! are held to is the caller's. A host program that opens sessions over its life has none of
//! those fixed, so this module is where they are settled:
//!
//! - The library is started on the first use, on memory the program placed for it
//!   ([`place_arena`]) or else on a block of the heap ([`HOST_ARENA`]).
//! - An identity or a set of roots is made once for each distinct PEM and lent for the program
//!   (the channel borrows `'static`), so a program that opens the same session a thousand times
//!   makes one of each.
//! - The time of each dial and of each accept is stated to the roots first
//!   ([`Trust::set_now`]), so a certificate that lapsed while the program ran is refused at the
//!   next handshake and not accepted for as long as the program lives.
//!
//! A dial and a listen present different material in one pico program (`connect_*` and `listen_*`
//! keys), and the channel's policy holds one identity, so the value holds a dial for each role.

#[cfg(feature = "event-ring")]
use core::cell::Cell;
use core::net::SocketAddr;
use core::num::NonZeroUsize;
use core::ptr::NonNull;

use alloc::boxed::Box;
use alloc::ffi::CString;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use wz_platform::os::Mutex;
use wz_platform::tls_material::{CapiTlsConfig, SessionTls, TlsRole};
use wz_runtime_coop::locator_text::parse_listen_locator;
use wz_runtime_coop::session_drive::Locator;
use wz_runtime_coop::stream_link::{DialPeer, StreamDial, StreamListen, StreamSocket};
use wz_runtime_coop::ClockSource;
use wz_session_core::transport_refusal::LinkOpenError;
use wz_tls_mbedtls::channel::{self, Identity, TlsError, Trust};
use wz_tls_mbedtls::stream::{ChainTrust, ClockedAccept, TlsDial, TlsListener, TlsStream};

/// The bytes the library's allocations come from on a host. The memory is zeroed and so reserved
/// and not touched until the library uses it; a session's use is measured by
/// [`channel::arena_peak`]. The size is a host program's room for sessions, not an image's
/// budget.
///
/// Measured against a count of sessions (a listener holding sessions from an OpenSSL client, with
/// an RSA-2048 certificate): a held session takes about 20 KB of the arena, and the arena took
/// 198 of them (4,040,772 B at the last) before it refused the next handshake. What bounds a
/// program first is the library's store of keys, four to a session, which the host build sizes to
/// this arena (`WZ_TLS_HOST` in `wz-tls-mbedtls`'s `wz_tls_crypto_config.h`); at the library's
/// default of 32 the same listener held 7. A handshake the arena or the store has no room for is
/// dropped and the peer sees a close, so a program that expects more than about 190 sessions at
/// once is the reason to raise this.
pub const HOST_ARENA: usize = 4 << 20;

/// Why a [`HostTls`] could not be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostTlsError {
    /// The config states material that cannot make a channel, for this reason.
    Config(&'static str),
    /// The library refused the material or could not start.
    Tls(TlsError),
}

impl core::fmt::Display for HostTlsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Config(why) => write!(f, "tls config: {why}"),
            Self::Tls(e) => write!(f, "tls library: {e:?}"),
        }
    }
}

impl core::error::Error for HostTlsError {}

impl From<TlsError> for HostTlsError {
    fn from(e: TlsError) -> Self {
        Self::Tls(e)
    }
}

/// A value the library made and the program keeps, lent for the program's life.
///
/// SAFETY of the marker traits: the library's state is process-wide and it keeps no lock of its
/// own; this module is only built with `wz-tls-mbedtls/host-lock`, which puts one mutex around
/// every call into it, so reaching a value from two threads is two calls that never overlap.
struct Kept<T>(T);

unsafe impl<T> Send for Kept<T> {}
unsafe impl<T> Sync for Kept<T> {}

/// Why memory for the library's arena was not taken or not given back
/// ([`place_arena`], [`release_arena`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArenaRefused {
    /// The library has started: on memory it keeps for the process (Mbed TLS's allocator is
    /// process-wide and the identities and roots made from it are lent for the program), or for
    /// a place, on memory a place can no longer change.
    Started,
}

/// The program's memory placed for the arena: the bytes at `base`, `len` of them.
struct Placed {
    base: NonNull<u8>,
    len: usize,
}

// SAFETY: the memory is the program's to hand over (`place_arena`'s contract) and is reached
// only under the arena's lock, by the one start that hands it to the library.
unsafe impl Send for Placed {}

/// Where the library starts, and whether it has.
enum ArenaState {
    /// Nothing placed: the first start takes [`HOST_ARENA`] bytes of the heap.
    Heap,
    /// The program's memory, the program's again until the library starts on it.
    Placed(Placed),
    /// Started (or refused to start), once for the process: `keeps_placed` when the library took
    /// the program's placed memory, which it then holds for the process.
    Started {
        result: Result<(), TlsError>,
        keeps_placed: bool,
    },
}

/// The arena the library starts on, settled once for the process: memory the program placed
/// before the first start, or the heap's block.
struct Arena {
    state: Mutex<ArenaState>,
}

impl Arena {
    const fn new() -> Self {
        Self {
            state: Mutex::new(ArenaState::Heap),
        }
    }

    fn place(&self, placed: Placed) -> Result<(), ArenaRefused> {
        let mut state = self.state.lock();
        if matches!(*state, ArenaState::Started { .. }) {
            return Err(ArenaRefused::Started);
        }
        *state = ArenaState::Placed(placed);
        Ok(())
    }

    fn release(&self) -> Result<(), ArenaRefused> {
        let mut state = self.state.lock();
        match *state {
            ArenaState::Started {
                keeps_placed: true, ..
            } => Err(ArenaRefused::Started),
            ArenaState::Started { .. } => Ok(()),
            _ => {
                *state = ArenaState::Heap;
                Ok(())
            }
        }
    }

    /// Start the library through `start` on the placed memory, or on the heap's block with none
    /// placed, once; later calls answer the first start's result. A library the program started
    /// itself (`State`) is used as it is, and leaves placed memory the program's.
    fn started(
        &self,
        start: impl FnOnce(&'static mut [u8]) -> Result<(), TlsError>,
    ) -> Result<(), TlsError> {
        let mut state = self.state.lock();
        if let ArenaState::Started { result, .. } = *state {
            return result;
        }
        let placed = matches!(*state, ArenaState::Placed(_));
        let arena: &'static mut [u8] = match &*state {
            // SAFETY: `place_arena`'s caller handed the `len` writable bytes at `base` over until
            // a release, which can no longer come once the state below is `Started` on them.
            ArenaState::Placed(at) => unsafe {
                core::slice::from_raw_parts_mut(at.base.as_ptr(), at.len)
            },
            _ => vec![0u8; HOST_ARENA].leak(),
        };
        let (result, keeps_placed) = match start(arena) {
            Err(TlsError::State) => (Ok(()), false),
            other => (other, placed),
        };
        *state = ArenaState::Started {
            result,
            keeps_placed,
        };
        result
    }
}

static ARENA: Arena = Arena::new();

/// Hand the library the `len` bytes at `base` for its arena: the first start of the process
/// takes them in place of [`HOST_ARENA`] bytes of the heap, and holds them for the process. A
/// second place before then replaces the first, whose memory is the program's again.
/// [`ArenaRefused::Started`] once the library has started; nothing is taken then.
///
/// # Safety
/// The `len` bytes at `base` are writable, and the program neither reads nor writes them, nor
/// frees them, until [`release_arena`] or another place gives them back; once the library has
/// started on them, never again.
pub unsafe fn place_arena(base: NonNull<u8>, len: NonZeroUsize) -> Result<(), ArenaRefused> {
    ARENA.place(Placed {
        base,
        len: len.get(),
    })
}

/// Give placed memory back while the library has not started on it, so that the first start
/// takes the heap's block: `Ok` also with nothing placed, or when the library started without
/// it. [`ArenaRefused::Started`] when the library started on the placed memory, which it keeps.
pub fn release_arena() -> Result<(), ArenaRefused> {
    ARENA.release()
}

/// Start the library on its arena ([`place_arena`], or the heap's block), once.
fn ensure_started() -> Result<(), HostTlsError> {
    ARENA.started(channel::start).map_err(HostTlsError::Tls)
}

fn c_string(pem: &[u8]) -> Result<CString, HostTlsError> {
    CString::new(pem).map_err(|_| HostTlsError::Config("a PEM holds a NUL byte"))
}

/// The identity made from `chain` and `key`, made once for each distinct pair.
fn identity(chain: &[u8], key: &[u8]) -> Result<&'static Identity, HostTlsError> {
    type Entry = (Vec<u8>, Vec<u8>, &'static Kept<Identity>);
    static MADE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    let mut made = MADE.lock();
    if let Some((_, _, kept)) = made.iter().find(|(c, k, _)| c == chain && k == key) {
        return Ok(&kept.0);
    }
    let id = Identity::from_pem(&c_string(chain)?, &c_string(key)?)?;
    let kept: &'static Kept<Identity> = Box::leak(Box::new(Kept(id)));
    made.push((chain.to_vec(), key.to_vec(), kept));
    Ok(&kept.0)
}

/// The roots made from `roots` (PEM), made once for each distinct bundle.
fn trust(roots: &[u8]) -> Result<&'static Trust, HostTlsError> {
    type Entry = (Vec<u8>, &'static Kept<Trust>);
    static MADE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    let mut made = MADE.lock();
    if let Some((_, kept)) = made.iter().find(|(r, _)| r == roots) {
        return Ok(&kept.0);
    }
    let made_now = Trust::roots(&c_string(roots)?, unix_now())?;
    let kept: &'static Kept<Trust> = Box::leak(Box::new(Kept(made_now)));
    made.push((roots.to_vec(), kept));
    Ok(&kept.0)
}

/// The wall clock in seconds since the Unix epoch, which every certificate of a chain is held
/// to; `None` for a clock set before the epoch, for which no date is a verdict. The host's own
/// call (`wz_host_sync::wall_clock`: `CLOCK_REALTIME`, or Windows' precise system time), so the
/// library reads the date without `std`, as it takes its locks and threads.
fn unix_now() -> Option<i64> {
    let (secs, _) = wz_host_sync::wall_clock()?;
    i64::try_from(secs).ok()
}

/// State the time of this dial or accept to the roots it verifies against.
fn state_the_time(roots: Option<&'static Trust>) {
    if let Some(roots) = roots {
        roots.set_now(unix_now());
    }
}

/// The `tls/` dial of a host stack: the secure channel over the streams `D` connects, under the
/// material a config resolved.
///
/// A role the config gives no material for is not carried: a `tls/` dial without roots, or a
/// `tls/` listen without a certificate chain and key, is [`LinkOpenError::Unsupported`], as the
/// tokio engine reports it, and never a connection in the clear.
///
/// An inbound handshake is timed on `C`, the clock the sessions it serves run on, so a session
/// on a time base the program moves gives its peers the time that base says has passed.
///
/// An endpoint whose locator stated material of its own is dialled or listened on with that
/// material ([`Self::from_session`]), as zenoh-pico makes each link of its endpoint's keys merged
/// over the session's (`vendor/zenoh-pico/src/link/unicast/tls.c` @
/// `static _z_config_t _z_tls_merge_config(`). A dial finds it by
/// the endpoint the stack dials (`StreamDial::dial_for`), the row of the session's that holds it
/// and its text, so two endpoints of one address, a host name and an address it resolves to, or
/// two locators that differ only in their config, each take their own; a listen finds it by the
/// address it binds, which no two listeners share.
#[derive(Clone)]
pub struct HostTls<D, C> {
    dialer: Option<TlsDial<D>>,
    dial_roots: Option<&'static Trust>,
    listener: Option<TlsDial<D, ClockedAccept<C>>>,
    listen_roots: Option<&'static Trust>,
    /// The dial of each endpoint that stated material of its own, by the endpoint's row and its
    /// text as the engine is handed it.
    own_dials: Vec<EndpointDial<D>>,
    /// The listener of each endpoint that stated material of its own, by the address it names:
    /// `None` when that material has no certificate chain and key.
    own_listens: Vec<(SocketAddr, Option<OwnListen<D, C>>)>,
}

/// A dialer's half of the channel and the roots it verifies the server against.
type OwnDial<D> = (TlsDial<D>, &'static Trust);

/// The dial of one endpoint of the session's own that stated material of its own.
#[derive(Clone)]
struct EndpointDial<D> {
    /// The endpoint's row among those the session dials.
    row: usize,
    /// The endpoint's text as the engine is handed it.
    endpoint: String,
    /// The dial its material makes: `None` when that material has no roots, so the dial is
    /// refused as the session's is.
    dial: Option<OwnDial<D>>,
}

impl<D> EndpointDial<D> {
    /// Whether this is the dial of `peer`: the session's own endpoint in its row, by the text the
    /// row holds. A dial no row holds is no endpoint's of these.
    fn is_of(&self, peer: DialPeer<'_>) -> bool {
        peer.row() == Some(self.row) && peer.endpoint() == self.endpoint
    }
}

/// A listener's half of the channel and the roots it verifies a client against.
type OwnListen<D, C> = (TlsDial<D, ClockedAccept<C>>, Option<&'static Trust>);

/// Whether `config` states any material the library has to be started for.
fn has_material(config: &CapiTlsConfig) -> bool {
    config.root_ca_pem.is_some()
        || config.listen_cert_pem.is_some()
        || config.listen_key_pem.is_some()
}

impl<D: StreamDial + Copy, C: ClockSource + Clone> HostTls<D, C>
where
    D::Stream: 'static,
{
    /// The dial over `inner`'s streams that `config` states. An inbound handshake that takes
    /// longer than `accept_timeout_ms` on `clock`, the sessions' clock, is dropped.
    ///
    /// A config with no TLS material makes a value that carries no `tls/` link.
    pub fn from_config(
        inner: D,
        config: &CapiTlsConfig,
        accept_timeout_ms: u64,
        clock: &C,
    ) -> Result<Self, HostTlsError> {
        if has_material(config) {
            ensure_started()?;
        }
        let (dialer, dial_roots) = Self::dial_of(inner, config)?;
        let (listener, listen_roots) = Self::listen_of(inner, config, accept_timeout_ms, clock)?
            .map_or((None, None), |(l, r)| (Some(l), r));
        Ok(Self {
            dialer,
            dial_roots,
            listener,
            listen_roots,
            own_dials: Vec::new(),
            own_listens: Vec::new(),
        })
    }

    /// The dial and the listen of a session's material: [`Self::from_config`] of the session's
    /// own, and, for each endpoint whose locator stated material of its own, the half of the
    /// channel its role uses, made of that material. An endpoint's material that cannot make its
    /// half refuses the value, as the session's does; a listen whose text names no address this
    /// engine listens on is never asked for, and makes nothing.
    pub fn from_session(
        inner: D,
        tls: &SessionTls,
        accept_timeout_ms: u64,
        clock: &C,
    ) -> Result<Self, HostTlsError> {
        let mut made = Self::from_config(inner, &tls.session, accept_timeout_ms, clock)?;
        for own in &tls.endpoints {
            if has_material(&own.tls) {
                ensure_started()?;
            }
            match own.role {
                TlsRole::Dial => {
                    // An endpoint with no roots has no dial, as a session without them has none:
                    // its dial is refused, never made with another endpoint's roots.
                    let dial = match Self::dial_of(inner, &own.tls)? {
                        (Some(dial), Some(roots)) => Some((dial, roots)),
                        _ => None,
                    };
                    made.own_dials.push(EndpointDial {
                        row: own.row,
                        endpoint: own.endpoint.clone(),
                        dial,
                    });
                }
                TlsRole::Listen => {
                    let Ok(Locator::Ip(at)) = parse_listen_locator(&own.endpoint) else {
                        continue;
                    };
                    let listen = Self::listen_of(inner, &own.tls, accept_timeout_ms, clock)?;
                    made.own_listens.push((at.at, listen));
                }
            }
        }
        Ok(made)
    }

    /// The dial `config` states and the roots it verifies against; none without roots.
    fn dial_of(
        inner: D,
        config: &CapiTlsConfig,
    ) -> Result<(Option<TlsDial<D>>, Option<&'static Trust>), HostTlsError> {
        let mutual = config.require_client_auth;

        // The dial verifies the server against the roots; under mutual TLS it presents the
        // `connect_*` pair, and a pair that is not whole is not presented, which the channel
        // refuses (a mutual policy missing its identity never connects).
        let (dialer, dial_roots) = match config.root_ca_pem.as_deref() {
            None => (None, None),
            Some(bundle) => {
                let roots = trust(bundle)?;
                let own = match config.client_auth_pair() {
                    Some((chain, key)) if mutual => Some(identity(chain, key)?),
                    _ => None,
                };
                let dial = TlsDial::chain(
                    inner,
                    ChainTrust {
                        identity: own,
                        roots: Some(roots),
                        mutual,
                        verify_name: config.verify_name_on_connect,
                    },
                );
                (Some(dial), Some(roots))
            }
        };
        Ok((dialer, dial_roots))
    }

    /// The listener `config` states and the roots it verifies a client against; `None` without
    /// a certificate chain and key.
    fn listen_of(
        inner: D,
        config: &CapiTlsConfig,
        accept_timeout_ms: u64,
        clock: &C,
    ) -> Result<Option<OwnListen<D, C>>, HostTlsError> {
        let mutual = config.require_client_auth;

        // The listen presents the `listen_*` pair; under mutual TLS it also requires a client
        // chain the roots vouch for.
        match (&config.listen_cert_pem, &config.listen_key_pem) {
            (None, None) => Ok(None),
            (Some(chain), Some(key)) => {
                let roots = match (mutual, config.root_ca_pem.as_deref()) {
                    (true, Some(bundle)) => Some(trust(bundle)?),
                    (true, None) => {
                        return Err(HostTlsError::Config(
                            "mutual TLS on a listener needs the roots that vouch for a client",
                        ))
                    }
                    (false, _) => None,
                };
                let dial = TlsDial::chain(
                    inner,
                    ChainTrust {
                        identity: Some(identity(chain, key)?),
                        roots,
                        mutual,
                        verify_name: false,
                    },
                )
                .with_accept(ClockedAccept {
                    clock: clock.clone(),
                    timeout_ms: accept_timeout_ms,
                });
                Ok(Some((dial, roots)))
            }
            _ => Err(HostTlsError::Config(
                "a listener needs both its certificate chain and its key",
            )),
        }
    }

    /// The dial of a link of `peer`'s endpoint and the roots it verifies against: the endpoint's
    /// own when its locator stated material, the session's otherwise, and for a dial no row of the
    /// session's holds.
    fn material_of(
        &self,
        peer: DialPeer<'_>,
    ) -> Result<(&TlsDial<D>, Option<&'static Trust>), LinkOpenError> {
        if let Some(own) = self.own_dials.iter().find(|own| own.is_of(peer)) {
            let (dial, roots) = own.dial.as_ref().ok_or(LinkOpenError::Unsupported)?;
            return Ok((dial, Some(*roots)));
        }
        let dialer = self.dialer.as_ref().ok_or(LinkOpenError::Unsupported)?;
        Ok((dialer, self.dial_roots))
    }

    /// Whether the config gave this value any `tls/` link to carry.
    pub fn carries_any(&self) -> bool {
        self.dialer.is_some()
            || self.listener.is_some()
            || self.own_dials.iter().any(|own| own.dial.is_some())
            || self.own_listens.iter().any(|(_, own)| own.is_some())
    }

    /// The roots a dial verifies the server against, which the time of each dial is stated to;
    /// one set of roots is made for each distinct bundle, so two values made from the same bundle
    /// lend the same one.
    pub fn dial_roots(&self) -> Option<&'static Trust> {
        self.dial_roots
    }

    /// The roots a listener verifies a client against under mutual TLS, as [`Self::dial_roots`].
    pub fn listen_roots(&self) -> Option<&'static Trust> {
        self.listen_roots
    }
}

impl<D: StreamDial + Copy, C: ClockSource + Clone> StreamDial for HostTls<D, C>
where
    D::Stream: 'static,
{
    type Stream = TlsStream<D::Stream>;

    fn dial(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.dial_for(to, DialPeer::NONE)
    }

    fn dial_for(&self, to: SocketAddr, peer: DialPeer<'_>) -> Result<Self::Stream, LinkOpenError> {
        let (dialer, roots) = self.material_of(peer)?;
        state_the_time(roots);
        dialer.dial_for(to, peer)
    }

    fn dial_started(&self, to: SocketAddr) -> Result<Self::Stream, LinkOpenError> {
        self.dial_started_for(to, DialPeer::NONE)
    }

    // The roots are told the time when the dial begins, as for a waiting dial: the chain is
    // verified in a handshake step of the same dial, moments later.
    fn dial_started_for(
        &self,
        to: SocketAddr,
        peer: DialPeer<'_>,
    ) -> Result<Self::Stream, LinkOpenError> {
        let (dialer, roots) = self.material_of(peer)?;
        state_the_time(roots);
        dialer.dial_started_for(to, peer)
    }

    fn listen(
        &self,
        at: SocketAddr,
    ) -> Result<Box<dyn StreamListen<Stream = Self::Stream>>, LinkOpenError> {
        let (listener, roots) = match self.own_listens.iter().find(|(own, _)| *own == at) {
            Some((_, own)) => {
                let (listener, roots) = own.as_ref().ok_or(LinkOpenError::Unsupported)?;
                (listener, *roots)
            }
            None => (
                self.listener.as_ref().ok_or(LinkOpenError::Unsupported)?,
                self.listen_roots,
            ),
        };
        state_the_time(roots);
        let inner = listener.listen_counted(at)?;
        Ok(Box::new(Timed {
            inner,
            roots,
            #[cfg(feature = "event-ring")]
            told: Cell::new(0),
        }))
    }
}

/// A listener that states the time to its roots before each accept, so a client chain that
/// lapsed while the program ran is refused at its handshake, and that tells the node's event log
/// of each connection the channel took and ended without a stream (`event-ring`).
struct Timed<S: StreamSocket + 'static, C> {
    inner: TlsListener<Box<dyn StreamListen<Stream = S>>, ClockedAccept<C>>,
    roots: Option<&'static Trust>,
    /// How many of the inner listener's drops the event log has been told of.
    #[cfg(feature = "event-ring")]
    told: Cell<u32>,
}

impl<S: StreamSocket + 'static, C: ClockSource + Clone> StreamListen for Timed<S, C> {
    type Stream = TlsStream<S>;

    fn local(&self) -> SocketAddr {
        self.inner.local()
    }

    fn accept(&self) -> Result<Option<Self::Stream>, LinkOpenError> {
        state_the_time(self.roots);
        let accepted = self.inner.accept();
        self.tell_the_log();
        accepted
    }
}

impl<S: StreamSocket + 'static, C> Timed<S, C> {
    /// One event for each drop since the last accept: why the connection ended, and the
    /// channel's own code. An arena or a key store with no room is `TLS_DROP_NO_ROOM`: both reach
    /// the channel as `OutOfMemory` (measured, `wz-tls-mbedtls/tests/arena_exhaustion.rs` and
    /// `tests/key_store_exhaustion.rs`; for the store the channel asks it, because Mbed TLS
    /// reports a full store as its generic handshake failure).
    #[cfg(feature = "event-ring")]
    fn tell_the_log(&self) {
        use wz_capi_port::observation::events::{
            emit_tls_handshake_dropped, TLS_DROP_NO_ROOM, TLS_DROP_OTHER, TLS_DROP_STALLED,
        };

        let dropped = self.inner.dropped();
        let new = dropped.saturating_sub(self.told.get());
        if new == 0 {
            return;
        }
        self.told.set(dropped);
        // At most one connection ends in an accept, so `last_drop` is the one just ended.
        let (why, code) = match self.inner.last_drop() {
            None => (TLS_DROP_STALLED, 0),
            Some(TlsError::OutOfMemory) => (TLS_DROP_NO_ROOM, 0),
            Some(TlsError::Code(code)) => (TLS_DROP_OTHER, code as u32),
            Some(_) => (TLS_DROP_OTHER, 0),
        };
        emit_tls_handshake_dropped(why, code);
    }

    #[cfg(not(feature = "event-ring"))]
    fn tell_the_log(&self) {}
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;

    use super::*;

    /// Memory a test places, leaked so that a start on it may keep it.
    fn placed(len: usize) -> Placed {
        let bytes: &'static mut [u8] = vec![0u8; len].leak();
        Placed {
            base: NonNull::from(bytes).cast::<u8>(),
            len,
        }
    }

    /// A start that records the arena it was handed and answers `answer`.
    fn recording(
        seen: &Cell<Option<(usize, usize)>>,
        answer: Result<(), TlsError>,
    ) -> impl FnOnce(&'static mut [u8]) -> Result<(), TlsError> + '_ {
        move |arena| {
            seen.set(Some((arena.as_ptr() as usize, arena.len())));
            answer
        }
    }

    /// The library starts on the memory placed last, which it keeps: a place and a release after
    /// the start are refused. Turned red by a start that takes the heap's block over placed memory.
    #[test]
    fn the_library_starts_on_the_memory_placed_last_and_keeps_it() {
        let arena = Arena::new();
        let first = placed(64);
        let second = placed(128);
        let second_at = second.base.as_ptr() as usize;
        assert_eq!(arena.place(first), Ok(()));
        assert_eq!(
            arena.place(second),
            Ok(()),
            "a second place replaces the first"
        );
        let seen = Cell::new(None);
        assert_eq!(arena.started(recording(&seen, Ok(()))), Ok(()));
        assert_eq!(seen.get(), Some((second_at, 128)));
        assert_eq!(arena.place(placed(32)), Err(ArenaRefused::Started));
        assert_eq!(arena.release(), Err(ArenaRefused::Started));
        let again = Cell::new(None);
        assert_eq!(arena.started(recording(&again, Ok(()))), Ok(()));
        assert_eq!(again.get(), None, "the library starts once");
    }

    /// Memory given back before the start is not what the library starts on: the heap's block
    /// is. A release with nothing placed is answered as given back. Turned red by a release that
    /// leaves the placed memory in place.
    #[test]
    fn memory_released_before_the_start_is_the_programs_again() {
        let arena = Arena::new();
        assert_eq!(arena.release(), Ok(()), "nothing placed");
        let memory = placed(64);
        let memory_at = memory.base.as_ptr() as usize;
        assert_eq!(arena.place(memory), Ok(()));
        assert_eq!(arena.release(), Ok(()));
        let seen = Cell::new(None);
        assert_eq!(arena.started(recording(&seen, Ok(()))), Ok(()));
        let (at, len) = seen.get().expect("started");
        assert_ne!(at, memory_at);
        assert_eq!(len, HOST_ARENA);
        assert_eq!(
            arena.release(),
            Ok(()),
            "the library keeps no memory of the program's"
        );
        assert_eq!(arena.place(placed(32)), Err(ArenaRefused::Started));
    }

    /// A library the program started itself leaves placed memory the program's, and a start
    /// that failed on placed memory keeps it, as the allocator was handed it. Turned red by a
    /// refusal that is not remembered.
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

    /// An endpoint's own dial is found by the row of the session's that holds it and the text that
    /// row holds: not by another row of the same text, which two locators that differ only in
    /// their config are, nor by a dial no row holds. Turned red by a dial found by its text alone.
    #[test]
    fn an_endpoints_own_dial_is_found_by_its_row_and_its_text() {
        const AT: &str = "tls/127.0.0.1:7447";
        let own = EndpointDial::<()> {
            row: 1,
            endpoint: String::from(AT),
            dial: None,
        };
        assert!(own.is_of(DialPeer::in_row(AT, 1)));
        assert!(
            !own.is_of(DialPeer::in_row(AT, 0)),
            "another row of one text"
        );
        assert!(!own.is_of(DialPeer::of(AT)), "a dial no row holds");
        assert!(
            !own.is_of(DialPeer::in_row("tls/127.0.0.1:7448", 1)),
            "another text in the row"
        );
        assert!(!own.is_of(DialPeer::NONE));
    }
}
