// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session opened with the behaviours the program names (`zext_open_named`,
//! `zext/behaviours.h`): a config that asks for one it did not name is refused by that behaviour's
//! name before anything is bound, dialled or joined.
//!
//! What no name covers belongs to every session. A name added later covers only what the release
//! that adds it adds, and neither a default nor a profile there was takes on what a name covers,
//! so a program built before is refused nothing new (`zext/behaviours.h` states the rule). A behaviour is asked for by what the
//! open would run, judged here, or by a call on the session, which that call refuses
//! ([`withheld`]).
//!
//! Each behaviour is answered by a function of its own, which holds its number and the statement
//! of what carries it out (`crate::carried`). The open behind this door states the named ones
//! alone, so a program that never names a behaviour whose bodies lie behind a pointer links none
//! of them; the bodies of a behaviour with no pointer are linked all the same.

use core::ffi::CStr;

use wz_session_core::endpoint::{read_endpoint, Scheme};
use wz_session_core::group_locator::UdpLink;
use wz_session_core::policy::{GroupKeyForm, KeySet, KeyWireForm, SessionPolicy};

use crate::abi::z_moved_config_t;
use crate::carried::{self, Carried, Carry};
use crate::config::{
    ConfigState, MULTICAST_SCOUTING_KEY, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
};
use crate::open_declared::{forgo_open, zext_open_options_t, zext_open_stated};
#[cfg(any(
    feature = "transfer-sender",
    feature = "segment-sender",
    feature = "publication-fallback"
))]
use crate::pubsub::z_loaned_publisher_t;
use crate::result::{ZResult, ZEXT_ERR_BEHAVIOUR_UNNAMED, Z_EINVAL, Z_ERR_NULL};
use crate::session::{
    group_opened, listened_link, names_no_link, open_config, open_flag, session_handle,
    z_loaned_session_t, z_open_options_t, z_owned_session_t,
};
use crate::sized::Out;
#[cfg(any(
    feature = "transfer-sender",
    feature = "segment-sender",
    feature = "publication-fallback"
))]
use crate::write_filter::filtered_at;

const DIAL_TCP: usize = 0;
const DIAL_UDP: usize = 1;
const DIAL_TLS: usize = 2;
const DIAL_DTLS: usize = 3;
const DIAL_WS: usize = 4;
const DIAL_SERIAL: usize = 5;
const LISTEN_TCP: usize = 6;
const LISTEN_UDP: usize = 7;
const LISTEN_TLS: usize = 8;
const LISTEN_DTLS: usize = 9;
const LISTEN_WS: usize = 10;
const LISTEN_SERIAL: usize = 11;
const GROUPS: usize = 12;
const PROGRAM_TRANSPORT: usize = 13;
pub(crate) const CONCURRENT_READS: usize = 14;
pub(crate) const HISTORIES: usize = 15;
pub(crate) const PROTECTED_SAMPLES: usize = 16;
pub(crate) const TRANSFERS: usize = 17;
pub(crate) const RECORDS: usize = 18;
pub(crate) const ADDRESSED: usize = 19;
pub(crate) const LINK_RULES: usize = 20;
pub(crate) const GOSSIP: usize = 21;
pub(crate) const ADMISSION: usize = 22;
pub(crate) const KEY_FORMS: usize = 23;
pub(crate) const LINK_SETS: usize = 24;
pub(crate) const SCOUTING: usize = 25;
pub(crate) const ADMIN_SPACE: usize = 26;
const PRE_SHARED_KEYS: usize = 27;
const DIAL_UNIXPIPE: usize = 28;
const LISTEN_UNIXPIPE: usize = 29;
const DIAL_QUIC: usize = 30;
const LISTEN_QUIC: usize = 31;
const COUNT: usize = 32;
// A named set is a bit each of one word.
const _: () = assert!(COUNT <= u32::BITS as usize);

/// The names, by number, in the order a refusal is told by.
const NAMES: [&CStr; COUNT] = [
    c"dial-tcp",
    c"dial-udp",
    c"dial-tls",
    c"dial-dtls",
    c"dial-ws",
    c"dial-serial",
    c"listen-tcp",
    c"listen-udp",
    c"listen-tls",
    c"listen-dtls",
    c"listen-ws",
    c"listen-serial",
    c"groups",
    c"program-transport",
    c"concurrent-reads",
    c"histories",
    c"protected-samples",
    c"transfers",
    c"records",
    c"addressed",
    c"link-rules",
    c"gossip",
    c"admission",
    c"key-forms",
    c"link-sets",
    c"scouting",
    c"admin-space",
    c"pre-shared-keys",
    c"dial-unixpipe",
    c"listen-unixpipe",
    c"dial-quic",
    c"listen-quic",
];

/// The behaviours this build carries. One it does not carry is not asked for here: no program can
/// name it, and the open refuses what states it, as `z_open` does.
const BUILT: u32 = {
    let peer = cfg!(feature = "peer");
    let carried = [
        (DIAL_TCP, cfg!(feature = "link-tcp")),
        (DIAL_UDP, cfg!(feature = "link-udp")),
        (DIAL_TLS, cfg!(feature = "link-tls")),
        (DIAL_DTLS, cfg!(feature = "link-dtls")),
        (DIAL_WS, cfg!(feature = "transport-link-ws")),
        (DIAL_SERIAL, cfg!(feature = "transport-link-serial")),
        (LISTEN_TCP, peer && cfg!(feature = "link-tcp")),
        (LISTEN_UDP, cfg!(feature = "udp-listen")),
        (LISTEN_TLS, peer && cfg!(feature = "link-tls")),
        (LISTEN_DTLS, peer && cfg!(feature = "link-dtls")),
        (LISTEN_WS, peer && cfg!(feature = "transport-link-ws")),
        (
            LISTEN_SERIAL,
            peer && cfg!(feature = "transport-link-serial"),
        ),
        (
            GROUPS,
            cfg!(any(
                feature = "multicast-transport",
                feature = "raweth-transport"
            )),
        ),
        (PROGRAM_TRANSPORT, cfg!(feature = "app-transport")),
        (CONCURRENT_READS, true),
        (HISTORIES, true),
        (PROTECTED_SAMPLES, true),
        (TRANSFERS, true),
        (RECORDS, true),
        (ADDRESSED, true),
        (LINK_RULES, true),
        (GOSSIP, true),
        (ADMISSION, true),
        (KEY_FORMS, true),
        (LINK_SETS, true),
        (
            SCOUTING,
            cfg!(any(feature = "scout", feature = "scout-mcu")),
        ),
        (ADMIN_SPACE, cfg!(feature = "admin-space")),
        (PRE_SHARED_KEYS, cfg!(feature = "link-tls-psk")),
        (DIAL_UNIXPIPE, cfg!(feature = "transport-link-unixpipe")),
        (
            LISTEN_UNIXPIPE,
            peer && cfg!(feature = "transport-link-unixpipe"),
        ),
        (DIAL_QUIC, cfg!(feature = "transport-link-quic")),
        (LISTEN_QUIC, peer && cfg!(feature = "transport-link-quic")),
    ];
    let mut built = 0;
    let mut rest: &[(usize, bool)] = &carried;
    while let [(number, is), tail @ ..] = rest {
        if *is {
            built |= 1 << *number;
        }
        rest = tail;
    }
    built
};

/// One behaviour, which a program holds by its address and reads nothing of.
#[repr(C)]
pub struct zext_behaviour_t {
    number: usize,
    /// What naming it states into the open's config.
    carry: Carry,
}

/// What naming the behaviour `number` states into the open's config: the pointer to what carries
/// it out, or nothing for one with no body behind a pointer.
const fn carry_of(number: usize) -> Carry {
    match number {
        PRE_SHARED_KEYS => carried::pre_shared_keys,
        DIAL_DTLS => carried::dial_dtls,
        LISTEN_DTLS => carried::listen_dtls,
        _ => carried::nothing,
    }
}

/// One function for each behaviour, declared where the build carries it.
macro_rules! behaviour {
    ($(#[$gate:meta])* $function:ident, $number:ident) => {
        /// The behaviour of this name (`zext/behaviours.h`), the same on every call.
        $(#[$gate])*
        #[no_mangle]
        pub extern "C" fn $function() -> *const zext_behaviour_t {
            static NAMED: zext_behaviour_t = zext_behaviour_t {
                number: $number,
                carry: carry_of($number),
            };
            &NAMED
        }
    };
}

behaviour!(
    #[cfg(feature = "link-tcp")]
    zext_behaviour_dial_tcp,
    DIAL_TCP
);
behaviour!(
    #[cfg(feature = "link-udp")]
    zext_behaviour_dial_udp,
    DIAL_UDP
);
behaviour!(
    #[cfg(feature = "link-tls")]
    zext_behaviour_dial_tls,
    DIAL_TLS
);
behaviour!(
    #[cfg(feature = "link-dtls")]
    zext_behaviour_dial_dtls,
    DIAL_DTLS
);
behaviour!(
    #[cfg(feature = "transport-link-ws")]
    zext_behaviour_dial_ws,
    DIAL_WS
);
behaviour!(
    #[cfg(feature = "transport-link-serial")]
    zext_behaviour_dial_serial,
    DIAL_SERIAL
);
behaviour!(
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    zext_behaviour_listen_tcp,
    LISTEN_TCP
);
behaviour!(
    #[cfg(feature = "udp-listen")]
    zext_behaviour_listen_udp,
    LISTEN_UDP
);
behaviour!(
    #[cfg(all(feature = "peer", feature = "link-tls"))]
    zext_behaviour_listen_tls,
    LISTEN_TLS
);
behaviour!(
    #[cfg(all(feature = "peer", feature = "link-dtls"))]
    zext_behaviour_listen_dtls,
    LISTEN_DTLS
);
behaviour!(
    #[cfg(all(feature = "peer", feature = "transport-link-ws"))]
    zext_behaviour_listen_ws,
    LISTEN_WS
);
behaviour!(
    #[cfg(all(feature = "peer", feature = "transport-link-serial"))]
    zext_behaviour_listen_serial,
    LISTEN_SERIAL
);
behaviour!(
    #[cfg(any(feature = "multicast-transport", feature = "raweth-transport"))]
    zext_behaviour_groups,
    GROUPS
);
behaviour!(
    #[cfg(feature = "app-transport")]
    zext_behaviour_program_transport,
    PROGRAM_TRANSPORT
);

behaviour!(zext_behaviour_concurrent_reads, CONCURRENT_READS);
behaviour!(zext_behaviour_histories, HISTORIES);
behaviour!(zext_behaviour_protected_samples, PROTECTED_SAMPLES);
behaviour!(zext_behaviour_transfers, TRANSFERS);
behaviour!(zext_behaviour_records, RECORDS);
behaviour!(zext_behaviour_addressed, ADDRESSED);
behaviour!(zext_behaviour_link_rules, LINK_RULES);
behaviour!(zext_behaviour_gossip, GOSSIP);
behaviour!(zext_behaviour_admission, ADMISSION);
behaviour!(zext_behaviour_key_forms, KEY_FORMS);
behaviour!(zext_behaviour_link_sets, LINK_SETS);
behaviour!(zext_behaviour_scouting, SCOUTING);
behaviour!(zext_behaviour_admin_space, ADMIN_SPACE);
behaviour!(zext_behaviour_pre_shared_keys, PRE_SHARED_KEYS);
behaviour!(zext_behaviour_dial_unixpipe, DIAL_UNIXPIPE);
behaviour!(zext_behaviour_listen_unixpipe, LISTEN_UNIXPIPE);
behaviour!(zext_behaviour_dial_quic, DIAL_QUIC);
behaviour!(zext_behaviour_listen_quic, LISTEN_QUIC);

/// Whether the session `zs` loans was opened without `behaviour`. A session any other door
/// opened was opened with every one; a null or closed loan is the door's own to refuse.
///
/// # Safety
/// `zs` is null or a live loan.
// Each of its callers lies behind a capability of its own, and a build may have none of them.
#[allow(dead_code)]
pub(crate) unsafe fn withheld(zs: *const z_loaned_session_t, behaviour: usize) -> bool {
    // SAFETY: the caller's.
    unsafe { session_handle(zs) }.is_some_and(|handle| handle.ext.unnamed & (1 << behaviour) != 0)
}

/// The code a door on the publisher `publisher` loans answers where its session was opened without
/// `behaviour`, and none where it has it; none for a loan the door refuses itself. Where the
/// session's value cannot be read, the code every door that cannot wait answers there.
///
/// # Safety
/// `publisher` is null or a live loaned publisher.
#[cfg(any(
    feature = "transfer-sender",
    feature = "segment-sender",
    feature = "publication-fallback"
))]
pub(crate) unsafe fn publisher_refused(
    publisher: *const z_loaned_publisher_t,
    behaviour: usize,
) -> Option<ZResult> {
    // SAFETY: the caller's.
    let engine = unsafe { filtered_at(publisher.cast()) }?.engine()?;
    match crate::session_value::SessionValue::of(&engine) {
        Ok(value) => value
            .withholds(behaviour)
            .then_some(ZEXT_ERR_BEHAVIOUR_UNNAMED),
        Err(code) => Some(code),
    }
}

/// Which behaviour an open was refused for (`zext/behaviours.h`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct zext_open_refused_t {
    /// The bytes of the program's struct.
    pub struct_size: usize,
    /// The behaviour's name, or null.
    pub behaviour: *const core::ffi::c_char,
    /// What asked for it, or null.
    pub asked_by: *const core::ffi::c_char,
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_open_refused_t);

impl zext_open_refused_t {
    fn of(told: Option<(&'static CStr, &'static CStr)>) -> Self {
        let (behaviour, asked_by) = match told {
            Some((behaviour, asked_by)) => (behaviour.as_ptr(), asked_by.as_ptr()),
            None => (core::ptr::null(), core::ptr::null()),
        };
        Self {
            struct_size: core::mem::size_of::<Self>(),
            behaviour,
            asked_by,
        }
    }
}

/// What a config asks for, each behaviour with the first thing that asked.
#[derive(Default)]
struct Asked([Option<&'static CStr>; COUNT]);

impl Asked {
    fn ask(&mut self, number: usize, by: &'static CStr) {
        if let Some(place) = self.0.get_mut(number) {
            place.get_or_insert(by);
        }
    }

    /// The first behaviour asked for, carried by the build, that `named` does not hold.
    fn unnamed(&self, named: u32) -> Option<(&'static CStr, &'static CStr)> {
        self.0
            .iter()
            .zip(NAMES)
            .enumerate()
            .filter(|(number, _)| BUILT & !named & (1 << number) != 0)
            .find_map(|(_, (by, name))| by.map(|by| (name, by)))
    }
}

/// The behaviour that dials a locator of `scheme` and the one that listens on it, or none for a
/// scheme no link of this ABI has a name for, which is the open's to refuse.
fn dials(scheme: Scheme) -> Option<(usize, usize)> {
    match scheme {
        Scheme::Tcp => Some((DIAL_TCP, LISTEN_TCP)),
        Scheme::Udp => Some((DIAL_UDP, LISTEN_UDP)),
        Scheme::Tls => Some((DIAL_TLS, LISTEN_TLS)),
        #[cfg(wz_core_dtls)]
        Scheme::Dtls => Some((DIAL_DTLS, LISTEN_DTLS)),
        Scheme::Ws => Some((DIAL_WS, LISTEN_WS)),
        Scheme::Serial => Some((DIAL_SERIAL, LISTEN_SERIAL)),
        Scheme::Unixpipe => Some((DIAL_UNIXPIPE, LISTEN_UNIXPIPE)),
        Scheme::Quic => Some((DIAL_QUIC, LISTEN_QUIC)),
        #[cfg(wz_core_quic_datagram)]
        Scheme::QuicDatagram => Some((DIAL_QUIC, LISTEN_QUIC)),
        // The raw Ethernet link is a group, dialled or listened on.
        Scheme::Reth => Some((GROUPS, GROUPS)),
        // No link of this ABI: the open refuses them.
        Scheme::Unnamed | Scheme::Other | Scheme::UnixsockStream | Scheme::Vsock => None,
    }
}

/// Ask for what `locator` needs of the link it names: its dial or its listener, the `dtls/` one
/// for a `tls/` locator that states that transport, and the pre-shared keys where it states them.
fn ask_of_locator(asked: &mut Asked, locator: &str, listen: bool, by: &'static CStr) {
    let Some(numbers) = dials(read_endpoint(locator).scheme) else {
        return;
    };
    // A build with no `tls/` link reads nothing of a locator past its scheme.
    #[cfg(not(any(feature = "transport-link-tls", feature = "tls-mbedtls")))]
    let (dial, heard) = numbers;
    #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
    let (mut dial, mut heard) = numbers;
    #[cfg(any(feature = "transport-link-tls", feature = "tls-mbedtls"))]
    if crate::tls_config::reads_tls_keys(locator) {
        if crate::tls_config::runs_dtls(locator) {
            (dial, heard) = (DIAL_DTLS, LISTEN_DTLS);
        }
        if crate::tls_config::names_psk(locator) {
            asked.ask(PRE_SHARED_KEYS, by);
        }
    }
    asked.ask(if listen { heard } else { dial }, by);
}

/// What the endpoints and groups `cfg` states ask for.
fn ask_of_endpoints(cfg: &ConfigState, asked: &mut Asked) {
    let connect = cfg.values(Z_CONFIG_CONNECT_KEY);
    // A group among the connect locators is joined only under the policy that says so, and only
    // where nothing is listened on; otherwise it is dialled as any `udp/` locator.
    let joined = match cfg.values(Z_CONFIG_LISTEN_KEY).first() {
        Some(_) => None,
        None => group_opened(None, false, connect, cfg.policies.policy().get()),
    };
    for locator in connect.iter() {
        if joined == Some(locator) {
            asked.ask(GROUPS, c"Z_CONFIG_CONNECT_KEY");
        } else {
            ask_of_locator(asked, locator, false, c"Z_CONFIG_CONNECT_KEY");
        }
    }
    for locator in cfg.values(Z_CONFIG_LISTEN_KEY).iter() {
        if matches!(
            listened_link(locator),
            Some(UdpLink::Group | UdpLink::UnpinnedGroup)
        ) {
            asked.ask(GROUPS, c"Z_CONFIG_LISTEN_KEY");
        } else {
            ask_of_locator(asked, locator, true, c"Z_CONFIG_LISTEN_KEY");
        }
    }
    #[cfg(feature = "session-groups")]
    if crate::session_groups::admission(cfg).is_some() {
        asked.ask(GROUPS, c"zext_config_group");
    }
    #[cfg(feature = "app-transport")]
    {
        if cfg.transport.is_some() {
            asked.ask(PROGRAM_TRANSPORT, c"zext_config_set_transport");
        }
        if cfg.policies.document_transport()
            == Some(wz_session_core::policy_document::DocumentTransport::Application)
        {
            asked.ask(PROGRAM_TRANSPORT, c"zext/transport");
        }
    }
}

/// What the policies the open would run under ask for: those the config states over those in force,
/// a default of the build among them, since the open runs it all the same.
fn ask_of_policies(cfg: &ConfigState, asked: &mut Asked) {
    let held = cfg.policies.policy();
    let policy = held.get();
    let by = c"the session's policies";
    // A session the program drives has one reader, its own steps, so the policy is off there.
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    let driven = cfg.drive == crate::drive_mode::Drive::Application;
    #[cfg(not(any(feature = "multi-thread", feature = "config-drive")))]
    let driven = false;
    if (policy.concurrent_reads() && !driven) || policy.lease_beside_read() {
        asked.ask(CONCURRENT_READS, by);
    }
    if policy.link_admission()
        || policy.interest_answer()
        || policy.link_takeover() != SessionPolicy::defaults().link_takeover()
    {
        asked.ask(ADMISSION, by);
    }
    if policy.key_wire_form() != KeyWireForm::Declared
        || policy.group_key_form() != GroupKeyForm::Whole
        || policy.key_set() == KeySet::Closed
    {
        asked.ask(KEY_FORMS, by);
    }
    if policy.entity_link_restriction() {
        asked.ask(LINK_SETS, by);
    }
    if policy.targeted_query() || policy.targeted_publication() {
        asked.ask(ADDRESSED, by);
    }
}

/// What the tables a door or a document wrote into `cfg` ask for.
fn ask_of_tables(cfg: &ConfigState, asked: &mut Asked) {
    #[cfg(feature = "key-set-closed")]
    if cfg.key_set.is_some() {
        asked.ask(KEY_FORMS, c"zext_config_set_key_set");
    }
    #[cfg(feature = "key-wire-forms")]
    {
        if cfg
            .beside()
            .is_some_and(|beside| states_key_ids(&beside.key_ids))
        {
            asked.ask(KEY_FORMS, c"zext_config_set_key_ids");
        }
        // One the heap has no room to copy is refused by the open, which copies it too.
        if cfg
            .policies
            .document_key_ids()
            .is_ok_and(|ids| states_key_ids(&ids))
        {
            asked.ask(KEY_FORMS, c"zext/key-ids");
        }
    }
    #[cfg(feature = "entity-link-table")]
    {
        if !cfg.link_sets.is_empty() {
            asked.ask(LINK_SETS, c"zext_config_set_link_sets");
        }
        #[cfg(feature = "config-document")]
        if !cfg.policies.document_link_sets().is_empty() {
            asked.ask(LINK_SETS, c"zext/link-sets");
        }
    }
    #[cfg(feature = "peer-slots")]
    if !cfg.peer_slots.is_empty() {
        asked.ask(LINK_SETS, c"zext_config_set_peer_slots");
    }
    #[cfg(feature = "link-settings")]
    if let Some(beside) = cfg.beside() {
        if !beside.link_settings.is_empty() {
            asked.ask(LINK_RULES, c"zext_config_set_link_settings");
        }
        if beside.link_settings.paths().any(|path| path.tasks().any()) {
            asked.ask(CONCURRENT_READS, c"zext_config_set_path");
        }
    }
    #[cfg(feature = "config-e2e")]
    if cfg.policies.document_e2e().is_some() {
        asked.ask(PROTECTED_SAMPLES, c"zext/e2e");
    }
    // A build with none of those tables reads nothing here.
    let _ = (cfg, asked);
}

#[cfg(feature = "key-wire-forms")]
fn states_key_ids(ids: &wz_session_core::shared_key_ids::KeyIdsAtOpen) -> bool {
    ids.holds_dictionary() || !ids.links.is_empty()
}

/// What the role of the session asks for: the nodes a peer gossips about, and the scout of a config
/// that names no link.
fn ask_of_role(cfg: &ConfigState, asked: &mut Asked) {
    // A config the open refuses to read asks nothing here: the open answers it.
    let Ok(open) = open_config(cfg) else {
        return;
    };
    #[cfg(feature = "gossip")]
    if crate::gossip::policy_at_open(&cfg.policies.document_gossip(), open.dial_whatami)
        .is_ok_and(|gossip| gossip.is_some())
    {
        asked.ask(GOSSIP, c"scouting/gossip");
    }
    // A flag the open cannot read is the open's to refuse.
    if names_no_link(cfg, &open) && open_flag(cfg.get(MULTICAST_SCOUTING_KEY), true) == Ok(true) {
        asked.ask(SCOUTING, c"Z_CONFIG_MULTICAST_SCOUTING_KEY");
    }
}

/// Everything `cfg` and `options` state that asks for a behaviour.
fn asked_by(cfg: &ConfigState, options: Option<&z_open_options_t>) -> Asked {
    let mut asked = Asked::default();
    ask_of_endpoints(cfg, &mut asked);
    ask_of_policies(cfg, &mut asked);
    ask_of_tables(cfg, &mut asked);
    ask_of_role(cfg, &mut asked);
    #[cfg(feature = "admin-space")]
    if options.is_some_and(|options| options.auto_start_admin_space) {
        asked.ask(ADMIN_SPACE, c"z_open_options_t.auto_start_admin_space");
    }
    #[cfg(not(feature = "admin-space"))]
    let _ = options;
    asked
}

/// The set of the `count` behaviours at `behaviours`, and what they state.
///
/// # Safety
/// `behaviours` is null or `count` pointers, each null or one a function of this library answered.
unsafe fn named(
    behaviours: *const *const zext_behaviour_t,
    count: usize,
) -> Result<(u32, Carried), ZResult> {
    let mut named = (0, Carried::default());
    if count == 0 {
        return Ok(named);
    }
    if behaviours.is_null() {
        return Err(Z_ERR_NULL);
    }
    for at in 0..count {
        let behaviour = behaviours.add(at).read().as_ref().ok_or(Z_EINVAL)?;
        named.0 |= 1 << behaviour.number;
        (behaviour.carry)(&mut named.1);
    }
    Ok(named)
}

/// Judge what `config` and `options` ask against the behaviours named, writing `refused` where
/// there is one, and leave in the config the set its session is opened without.
///
/// # Safety
/// As [`zext_open_named`]'s.
unsafe fn judged(
    config: *mut z_moved_config_t,
    options: *const z_open_options_t,
    behaviours: *const *const zext_behaviour_t,
    count: usize,
    refused: *mut zext_open_refused_t,
) -> Result<(), ZResult> {
    let refused = if refused.is_null() {
        None
    } else {
        Some(Out::of(refused)?)
    };
    if let Some(refused) = &refused {
        refused.put(&zext_open_refused_t::of(None));
    }
    let (named, carried) = named(behaviours, count)?;
    // A null config, or one that holds nothing, is the open's to refuse.
    let Some(cfg) = ConfigState::moved_mut(config) else {
        return Ok(());
    };
    let Some((name, by)) = asked_by(cfg, options.as_ref()).unnamed(named) else {
        cfg.unnamed = !named;
        cfg.carried = carried;
        return Ok(());
    };
    if let Some(refused) = &refused {
        refused.put(&zext_open_refused_t::of(Some((name, by))));
    }
    wz_session_core::diag_error!(
        "zext_open_named: {} asks for the behaviour {}, which the program did not name",
        by.to_str().unwrap_or_default(),
        name.to_str().unwrap_or_default()
    );
    Err(ZEXT_ERR_BEHAVIOUR_UNNAMED)
}

/// `zext_open` of a config that asks for no behaviour but the `behaviour_count` ones at
/// `behaviours`. A config that asks for another is consumed, the declarations of `ext` let go of,
/// and `ZEXT_ERR_BEHAVIOUR_UNNAMED` answered, `refused` naming the first such behaviour.
///
/// `ZEXT_ERR_NULL` for a null `behaviours` with a count; `Z_EINVAL` for a null entry, or a
/// `refused` shorter than its base. Every other answer is `zext_open`'s.
///
/// # Safety
/// `session`, `config`, `options` and `ext` as `zext_open` requires. `behaviours` is null or
/// `behaviour_count` pointers, each null or one a function of this library answered. `refused` is
/// null or holds its `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_open_named(
    session: *mut z_owned_session_t,
    config: *mut z_moved_config_t,
    behaviours: *const *const zext_behaviour_t,
    behaviour_count: usize,
    options: *const z_open_options_t,
    ext: *const zext_open_options_t,
    refused: *mut zext_open_refused_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let _told = crate::ffi::HandsOn;
        match judged(config, options, behaviours, behaviour_count, refused) {
            Ok(()) => crate::ffi::step(|| zext_open_stated(session, config, options, ext)),
            Err(code) => {
                forgo_open(session, config, ext);
                code
            }
        }
    })
}

/// `zext_open_from` with the behaviours of [`zext_open_named`]: the table is stated into a config,
/// which is judged as any other.
///
/// # Safety
/// `table`, `len` and `device` as `zext_open_from` requires, the rest as [`zext_open_named`].
#[cfg(feature = "open-table")]
#[no_mangle]
pub unsafe extern "C" fn zext_open_from_named(
    session: *mut z_owned_session_t,
    table: *const crate::open_table::door::zext_open_table_t,
    len: usize,
    device: *const crate::open_table::door::zext_open_device_t,
    behaviours: *const *const zext_behaviour_t,
    behaviour_count: usize,
    options: *const z_open_options_t,
    ext: *const zext_open_options_t,
    refused: *mut zext_open_refused_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        let _told = crate::ffi::HandsOn;
        let mut config = crate::abi::z_owned_config_t::null_value();
        let stated = crate::open_table::door::state_open(&mut config, table, len, device);
        let config = core::ptr::from_mut(&mut config).cast::<z_moved_config_t>();
        // A table that was not stated whole is not judged: nothing is named, which is written as
        // a judgment of no config writes it.
        let judged = match stated {
            Ok(()) => judged(config, options, behaviours, behaviour_count, refused),
            Err(code) => judged(
                core::ptr::null_mut(),
                options,
                behaviours,
                behaviour_count,
                refused,
            )
            .and(Err(code)),
        };
        match judged {
            Ok(()) => crate::ffi::step(|| zext_open_stated(session, config, options, ext)),
            Err(code) => {
                forgo_open(session, config, ext);
                code
            }
        }
    })
}

#[cfg(all(test, feature = "link-tcp"))]
mod tests {
    use super::*;
    use crate::abi::z_owned_config_t;
    use crate::config::{
        z_config_default, z_config_loan_mut, z_config_move, zp_config_insert, Z_CONFIG_MODE_KEY,
    };
    use crate::open_declared::zext_open;
    use crate::result::Z_OK;
    use std::ffi::CString;

    fn config(entries: &[(u8, &str)]) -> z_owned_config_t {
        let mut owned = z_owned_config_t::null_value();
        // SAFETY: a live local, then a live config and live strings.
        unsafe {
            assert_eq!(z_config_default(&mut owned), Z_OK);
            for (key, value) in entries {
                let value = CString::new(*value).unwrap();
                let loan = z_config_loan_mut(&mut owned);
                assert_eq!(zp_config_insert(loan, *key, value.as_ptr()), Z_OK);
            }
        }
        owned
    }

    fn blank() -> zext_open_refused_t {
        zext_open_refused_t::of(Some((c"left", c"over")))
    }

    fn no_session() -> z_owned_session_t {
        let mut session = core::mem::MaybeUninit::<z_owned_session_t>::uninit();
        // SAFETY: the function writes the whole null session into a live local.
        unsafe {
            crate::session::z_internal_session_null(session.as_mut_ptr());
            session.assume_init()
        }
    }

    fn text(at: *const core::ffi::c_char) -> Option<&'static str> {
        // SAFETY: a text of this library, or null.
        (!at.is_null()).then(|| unsafe { CStr::from_ptr(at) }.to_str().unwrap())
    }

    /// Open `entries` naming `named`: the code, and what `refused` was told. A session that
    /// opened is dropped.
    fn open(
        entries: &[(u8, &str)],
        named: &[*const zext_behaviour_t],
    ) -> (ZResult, Option<&'static str>, Option<&'static str>) {
        let mut owned = config(entries);
        let mut session = no_session();
        let mut refused = blank();
        // SAFETY: live locals, a moved config, and behaviours a function answered.
        let code = unsafe {
            zext_open_named(
                &mut session,
                z_config_move(&mut owned),
                named.as_ptr(),
                named.len(),
                core::ptr::null(),
                core::ptr::null(),
                &mut refused,
            )
        };
        assert!(owned.handle.is_null(), "the config is consumed");
        if code == Z_OK {
            // SAFETY: a session this test opened.
            unsafe { crate::session::z_session_drop(crate::session::z_session_move(&mut session)) };
        } else {
            assert!(session._val.is_null(), "no session is left");
        }
        (code, text(refused.behaviour), text(refused.asked_by))
    }

    const DIALLED: &str = "tcp/127.0.0.1:1";

    /// Turned red by a judgment that takes a config with nothing named.
    #[test]
    fn a_dial_that_is_not_named_is_refused_by_name() {
        assert_eq!(
            open(&[(Z_CONFIG_CONNECT_KEY, DIALLED)], &[]),
            (
                ZEXT_ERR_BEHAVIOUR_UNNAMED,
                Some("dial-tcp"),
                Some("Z_CONFIG_CONNECT_KEY")
            )
        );
    }

    /// Turned red by `named` letting one behaviour stand for another.
    #[cfg(feature = "peer")]
    #[test]
    fn a_name_allows_its_own_behaviour_alone_and_the_first_missing_is_told() {
        let both = [
            (Z_CONFIG_MODE_KEY, "peer"),
            (Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:0"),
            (Z_CONFIG_CONNECT_KEY, DIALLED),
        ];
        assert_eq!(open(&both, &[]).1, Some("dial-tcp"));
        assert_eq!(
            open(
                &both,
                &[zext_behaviour_dial_tcp(), zext_behaviour_dial_tcp()]
            ),
            (
                ZEXT_ERR_BEHAVIOUR_UNNAMED,
                Some("listen-tcp"),
                Some("Z_CONFIG_LISTEN_KEY")
            )
        );
        assert_eq!(
            open(&both[..2], &[zext_behaviour_dial_tcp()]).1,
            Some("listen-tcp")
        );
    }

    /// A named behaviour is not refused: the answer is the open's own, here of a locator no node
    /// answers at and of the listen port pico has no listener for, so that no case waits on the
    /// network. Turned red by a named behaviour still being refused.
    #[cfg(feature = "peer")]
    #[test]
    fn a_config_that_asks_for_what_is_named_is_answered_by_the_open() {
        let cases: [&[(u8, &str)]; 2] = [
            &[(Z_CONFIG_CONNECT_KEY, DIALLED)],
            &[
                (Z_CONFIG_MODE_KEY, "peer"),
                (Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:0"),
            ],
        ];
        for entries in cases {
            let mut owned = config(entries);
            let mut session = no_session();
            // SAFETY: live locals and a moved config.
            let unchanged = unsafe {
                zext_open(
                    &mut session,
                    z_config_move(&mut owned),
                    core::ptr::null(),
                    core::ptr::null(),
                )
            };
            assert_ne!(unchanged, Z_OK, "no session is opened of this case");
            // A peer asks for gossip too, and a build may ask more by its own defaults.
            let named = all_but(None);
            assert_eq!(open(entries, &named), (unchanged, None, None));
        }
    }

    /// Turned red by a group read as a dial or a listener.
    #[cfg(all(feature = "peer", feature = "multicast-transport"))]
    #[test]
    fn a_group_to_listen_on_asks_for_groups() {
        let grouped = [
            (Z_CONFIG_MODE_KEY, "peer"),
            (Z_CONFIG_LISTEN_KEY, "udp/224.0.0.224:7447#iface=lo"),
        ];
        assert_eq!(open(&grouped, &[]).1, Some("groups"));
    }

    /// Turned red by a document that asks for the program's transport read as asking nothing.
    #[cfg(all(feature = "app-transport", feature = "config-document"))]
    #[test]
    fn a_document_that_asks_for_the_programs_transport_asks_for_it_by_name() {
        let mut owned = config(&[]);
        let mut session = no_session();
        let mut refused = blank();
        let document = CString::new("{ zext: { transport: \"application\" } }").unwrap();
        // SAFETY: live locals and a live string.
        let code = unsafe {
            assert_eq!(
                crate::config_policy::zext_config_apply_document(
                    z_config_loan_mut(&mut owned),
                    document.as_ptr()
                ),
                Z_OK
            );
            zext_open_named(
                &mut session,
                z_config_move(&mut owned),
                core::ptr::null(),
                0,
                core::ptr::null(),
                core::ptr::null(),
                &mut refused,
            )
        };
        assert_eq!(code, ZEXT_ERR_BEHAVIOUR_UNNAMED);
        assert_eq!(text(refused.behaviour), Some("program-transport"));
        assert_eq!(text(refused.asked_by), Some("zext/transport"));
    }

    /// Turned red by an argument taken that the door says it refuses, or a `refused` written short.
    #[test]
    fn arguments_the_door_cannot_use_are_refused_and_the_config_consumed() {
        let run = |behaviours: *const *const zext_behaviour_t,
                   count: usize,
                   refused: *mut zext_open_refused_t| {
            let mut owned = config(&[(Z_CONFIG_CONNECT_KEY, DIALLED)]);
            let mut session = no_session();
            // SAFETY: live locals; the array and the struct are as each case states them.
            let code = unsafe {
                zext_open_named(
                    &mut session,
                    z_config_move(&mut owned),
                    behaviours,
                    count,
                    core::ptr::null(),
                    core::ptr::null(),
                    refused,
                )
            };
            assert!(owned.handle.is_null(), "the config is consumed");
            code
        };
        let no_entry = [core::ptr::null::<zext_behaviour_t>()];
        assert_eq!(run(core::ptr::null(), 1, core::ptr::null_mut()), Z_ERR_NULL);
        assert_eq!(run(no_entry.as_ptr(), 1, core::ptr::null_mut()), Z_EINVAL);
        let mut short = blank();
        short.struct_size = core::mem::size_of::<usize>();
        assert_eq!(run(core::ptr::null(), 0, &mut short), Z_EINVAL);
        assert_eq!(text(short.behaviour), Some("left"), "nothing is written");
        assert_eq!(
            run(core::ptr::null(), 0, core::ptr::null_mut()),
            ZEXT_ERR_BEHAVIOUR_UNNAMED
        );
    }
    /// A table's statements are judged as a config's. Turned red by `zext_open_from_named` opening
    /// what it did not judge, or by one that is no table leaving `refused` as it was handed.
    #[cfg(feature = "open-table-tool")]
    #[test]
    fn a_table_that_asks_for_what_is_not_named_is_refused_by_name() {
        let mut owned = config(&[(Z_CONFIG_CONNECT_KEY, DIALLED)]);
        // SAFETY: a live loaned config.
        let made =
            unsafe { crate::open_table::tool::table_of_config(z_config_loan_mut(&mut owned), 0) }
                .expect("a table");
        // SAFETY: the config this test made.
        unsafe { crate::config::z_config_drop(z_config_move(&mut owned)) };
        let words: Vec<u32> = made
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u32::from_ne_bytes(*word))
            .collect();
        let words: &'static [u32] = words.leak();
        let open = |table: *const u32| {
            let mut session = no_session();
            let mut refused = blank();
            // SAFETY: live locals, and a table that lasts as long as the process or null.
            let code = unsafe {
                zext_open_from_named(
                    &mut session,
                    table.cast(),
                    made.len(),
                    core::ptr::null(),
                    core::ptr::null(),
                    0,
                    core::ptr::null(),
                    core::ptr::null(),
                    &mut refused,
                )
            };
            (code, text(refused.behaviour))
        };
        assert_eq!(
            open(words.as_ptr()),
            (ZEXT_ERR_BEHAVIOUR_UNNAMED, Some("dial-tcp"))
        );
        assert_eq!(open(core::ptr::null()), (Z_ERR_NULL, None));
    }
    /// Every link this build carries, dialled and listened on, asks for the behaviour of its own
    /// name. Turned red by a scheme `dials` does not read, or a listener's number taken for
    /// another's.
    #[test]
    fn every_carried_link_asks_for_the_behaviour_of_its_own_name() {
        let peer = cfg!(feature = "peer");
        let links = [
            ("tcp/127.0.0.1:1", "tcp", cfg!(feature = "link-tcp"), peer),
            (
                "udp/127.0.0.1:1",
                "udp",
                cfg!(feature = "link-udp"),
                cfg!(feature = "udp-listen"),
            ),
            ("tls/127.0.0.1:1", "tls", cfg!(feature = "link-tls"), peer),
            (
                "dtls/127.0.0.1:1",
                "dtls",
                cfg!(feature = "link-dtls"),
                peer,
            ),
            (
                "ws/127.0.0.1:1",
                "ws",
                cfg!(feature = "transport-link-ws"),
                peer,
            ),
            (
                "serial//dev/wz-none#baudrate=115200",
                "serial",
                cfg!(feature = "transport-link-serial"),
                peer,
            ),
            (
                "unixpipe//tmp/wz-none",
                "unixpipe",
                cfg!(feature = "transport-link-unixpipe"),
                peer,
            ),
            (
                "quic/127.0.0.1:1",
                "quic",
                cfg!(feature = "transport-link-quic"),
                peer,
            ),
        ];
        for (locator, scheme, carried, listens) in links {
            if !carried {
                continue;
            }
            // Every other behaviour is named, so that what the build asks by its own defaults
            // is not what is told.
            let all_but_named = |name: &str| {
                let number = NAMES.iter().position(|at| at.to_str() == Ok(name));
                all_but(Some(number.expect("a behaviour of this name")))
            };
            let dialled = format!("dial-{scheme}");
            assert_eq!(
                open(&[(Z_CONFIG_CONNECT_KEY, locator)], &all_but_named(&dialled)).1,
                Some(dialled.as_str()),
                "{locator}"
            );
            if listens {
                let heard = [(Z_CONFIG_MODE_KEY, "peer"), (Z_CONFIG_LISTEN_KEY, locator)];
                let listened = format!("listen-{scheme}");
                assert_eq!(
                    open(&heard, &all_but_named(&listened)).1,
                    Some(listened.as_str()),
                    "{locator}"
                );
            }
        }
    }

    /// A refused open lets go of the declarations it was handed, as `zext_open`'s refusals do.
    /// Turned red by a refusal that leaves a moved closure with the program.
    #[test]
    fn a_refused_open_lets_go_of_its_declarations_closures() {
        use crate::open_declared::tests::{counted_closure, subscriber};
        use crate::open_declared::ZEXT_DECLARE_SUBSCRIBER;
        use crate::pubsub::{z_closure_sample_move, z_internal_subscriber_check};
        use core::sync::atomic::{AtomicUsize, Ordering};

        let key = crate::abi::z_loaned_keyexpr_t::borrowed("demo/od".as_ptr(), "demo/od".len());
        // No behaviour named, and an array of behaviours that is not there.
        for (count, expected) in [(0, ZEXT_ERR_BEHAVIOUR_UNNAMED), (1, Z_ERR_NULL)] {
            let drops = AtomicUsize::new(0);
            let mut closure = counted_closure(&drops);
            let mut owned = config(&[(Z_CONFIG_CONNECT_KEY, DIALLED)]);
            let mut session = no_session();
            // SAFETY: every pointer is to a live value of this frame, of the kind its element
            // names.
            unsafe {
                let mut heard: crate::pubsub::z_owned_subscriber_t = core::mem::zeroed();
                let mut declarations = [subscriber(
                    ZEXT_DECLARE_SUBSCRIBER,
                    &key,
                    z_closure_sample_move(&mut closure),
                    &mut heard,
                )];
                let ext = zext_open_options_t {
                    declarations: declarations.as_mut_ptr(),
                    count: declarations.len(),
                    ..zext_open_options_t::DEFAULT
                };
                assert_eq!(
                    zext_open_named(
                        &mut session,
                        z_config_move(&mut owned),
                        core::ptr::null(),
                        count,
                        core::ptr::null(),
                        &ext,
                        core::ptr::null_mut(),
                    ),
                    expected
                );
                assert!(!z_internal_subscriber_check(&heard));
            }
            assert_eq!(drops.load(Ordering::SeqCst), 1);
        }
    }

    /// What a config that states its mode and at most one endpoint asks for: the defaults of the
    /// build among it. A release that puts by default anything more under a name refuses a program
    /// built before it (`zext/behaviours.h`, the names and what they cover).
    #[cfg(all(feature = "peer", feature = "config-policy", feature = "link-tcp"))]
    #[test]
    fn a_default_asks_for_these_behaviours_and_no_other() {
        let asked = |pairs: &[(u8, &str)]| -> Vec<&CStr> {
            let asked = asked_of(config(pairs), None);
            asked
                .0
                .iter()
                .zip(NAMES)
                .enumerate()
                .filter(|(number, (by, _))| by.is_some() && BUILT & (1 << number) != 0)
                .map(|(_, (_, name))| name)
                .collect()
        };
        let expected = |names: &[(&'static CStr, bool)]| -> Vec<&CStr> {
            let lease = cfg!(feature = "lease-beside-read");
            let gossip = cfg!(feature = "gossip");
            let scouting = cfg!(any(feature = "scout", feature = "scout-mcu"));
            [
                (c"dial-tcp", false),
                (c"listen-tcp", false),
                (c"concurrent-reads", lease),
                (c"gossip", gossip),
                (c"scouting", scouting),
            ]
            .into_iter()
            .filter_map(|(name, by_default)| {
                names
                    .iter()
                    .find(|(stated, _)| *stated == name)
                    .is_some_and(|(_, on)| *on || by_default)
                    .then_some(name)
            })
            .collect()
        };
        assert_eq!(
            asked(&[(Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:1")]),
            expected(&[(c"dial-tcp", true), (c"concurrent-reads", false)])
        );
        assert_eq!(
            asked(&[
                (Z_CONFIG_MODE_KEY, "peer"),
                (Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:1")
            ]),
            expected(&[
                (c"listen-tcp", true),
                (c"concurrent-reads", false),
                (c"gossip", false)
            ])
        );
        assert_eq!(
            asked(&[]),
            expected(&[(c"concurrent-reads", false), (c"scouting", false)])
        );
    }

    /// Every behaviour of the library but `without`, as a program would name them.
    fn all_but(without: Option<usize>) -> Vec<*const zext_behaviour_t> {
        static EVERY: std::sync::OnceLock<Vec<zext_behaviour_t>> = std::sync::OnceLock::new();
        EVERY
            .get_or_init(|| {
                (0..COUNT)
                    .map(|number| zext_behaviour_t {
                        number,
                        carry: carry_of(number),
                    })
                    .collect()
            })
            .iter()
            .filter(|behaviour| Some(behaviour.number) != without)
            .map(core::ptr::from_ref)
            .collect()
    }

    /// What the config `owned` and `options` ask for; the config is let go of.
    #[cfg(all(feature = "peer", feature = "config-policy"))]
    fn asked_of(mut owned: z_owned_config_t, options: Option<&z_open_options_t>) -> Asked {
        // SAFETY: the state of a config this test made and has not let go of.
        let asked = asked_by(unsafe { &*owned.handle.cast::<ConfigState>() }, options);
        // SAFETY: the config is this frame's.
        unsafe { crate::config::z_config_drop(z_config_move(&mut owned)) };
        asked
    }

    /// Naming the pre-shared keys states what makes them and leaving them out states none, while an
    /// open that names nothing states what naming every behaviour does. Turned red by a behaviour
    /// whose statement is missing from [`carry_of`] or from [`Carried::every`].
    #[cfg(feature = "link-tls-psk")]
    #[test]
    fn what_a_named_behaviour_states_is_what_an_open_without_names_states() {
        // SAFETY: arrays of behaviours this test made, each of its own length.
        let stated = |without| unsafe {
            let named_by = all_but(without);
            named(named_by.as_ptr(), named_by.len()).map(|(_, carried)| {
                (
                    carried.pre_shared_keys.is_some(),
                    #[cfg(feature = "link-dtls")]
                    carried.dtls.stated(),
                )
            })
        };
        #[cfg(not(feature = "link-dtls"))]
        {
            assert_eq!(stated(None), Ok((true,)));
            assert_eq!(stated(Some(PRE_SHARED_KEYS)), Ok((false,)));
        }
        #[cfg(feature = "link-dtls")]
        {
            assert_eq!(stated(None), Ok((true, (true, true))));
            assert_eq!(stated(Some(PRE_SHARED_KEYS)), Ok((false, (true, true))));
            assert_eq!(stated(Some(DIAL_DTLS)), Ok((true, (false, true))));
            #[cfg(feature = "peer")]
            assert_eq!(stated(Some(LISTEN_DTLS)), Ok((true, (true, false))));
            assert_eq!(Carried::every().dtls.stated(), (true, true));
            assert_eq!(Carried::default().dtls.stated(), (false, false));
        }
        assert!(Carried::every().pre_shared_keys.is_some());
        assert!(Carried::default().pre_shared_keys.is_none());
    }

    /// A config field added to the state is read for what it asks, or left out on purpose here:
    /// this names every field, so one more does not compile. The endpoints and the role lie in
    /// `entries`, the policies and a document's tables in `policies`.
    #[allow(dead_code)]
    fn every_config_field_is_classified(state: &ConfigState) {
        let ConfigState {
            // Asked for: endpoints, the mode and the scouting flags.
            entries: _,
            // Stated by the door, not asked for: what carries out the named behaviours.
            carried: _,
            // Asked for: the policies in force and what a document states.
            policies: _,
            // Asked for: "program-transport".
            #[cfg(feature = "app-transport")]
                transport: _,
            // Asked for: "key-forms", "link-rules", "concurrent-reads" and "groups".
            #[cfg(any(
                feature = "key-wire-forms",
                feature = "link-settings",
                feature = "session-groups"
            ))]
                beside: _,
            // Of every session: its clock, its randomness, who drives it, where its memory and
            // its listeners' shares lie.
            #[cfg(feature = "time-base")]
                time_base: _,
            #[cfg(feature = "entropy-source")]
                entropy: _,
            #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
                drive: _,
            #[cfg(feature = "object-pool-region")]
                region: _,
            #[cfg(feature = "listen-set")]
                listen_shares: _,
            // Asked for: "link-sets" and "key-forms".
            #[cfg(feature = "entity-link-table")]
                link_sets: _,
            #[cfg(feature = "peer-slots")]
                peer_slots: _,
            #[cfg(feature = "key-set-closed")]
                key_set: _,
            // What the config is, and what the judgment itself leaves.
            made_of_null: _,
            unnamed: _,
        } = state;
    }

    /// The wz functions that take a session, or a publisher or querier of one, and ask for a
    /// behaviour: each is refused without it, by a call or by the open it is.
    const ASKING_FUNCTIONS: &[(&str, usize)] = &[
        ("zext_declare_advanced_publisher", HISTORIES),
        ("zext_declare_advanced_subscriber", HISTORIES),
        ("zext_replay_publisher_new_in", HISTORIES),
        ("zext_replay_subscriber_new_in", HISTORIES),
        ("zext_segment_sender_put", TRANSFERS),
        ("zext_transfer_sender_put", TRANSFERS),
        ("zext_transfer_endpoint_bind", TRANSFERS),
        ("zext_declare_link_events_listener", RECORDS),
        ("zext_session_get_counts", RECORDS),
        ("zext_session_send_wait", RECORDS),
        // By the report of what each link made of it, which their options name.
        ("zext_put", LINK_RULES),
        ("zext_publisher_put", LINK_RULES),
        ("zext_publisher_delete", LINK_RULES),
        ("zext_delete", LINK_RULES),
        ("zext_get", LINK_RULES),
    ];

    /// The rest of them: what each does belongs to every session. A destination, a set of links, a
    /// retry or a protected sample they state is a policy's or a document's, judged at the open.
    const FUNCTIONS_OF_EVERY_SESSION: &str = "
        zext_open_named zext_open_from_named zext_open zext_open_from zext_close
        zext_session_start zext_session_step zext_session_get_state zext_session_redeclare
        zext_session_get_task_count zext_session_get_task_name zext_session_task_arm
        zext_session_task_run zext_session_task_cancel zext_session_task_set_attributes
        zext_session_get_memory zext_session_get_memory_row zext_session_get_links
        zext_session_get_endpoint zext_session_get_stream_supervisor zext_link_get_facts
        zext_session_set_history_clock zext_session_set_history_queryables zext_snapshot_poll
        zext_publisher_get_matching_links zext_querier_get_matching_links
        zext_publisher_get_link_set zext_querier_get_link_set zext_declare_publisher
        zext_publisher_get_settings zext_publisher_set_settings zext_publisher_get_encoding
        zext_publisher_set_metadata zext_publisher_get_metadata zext_publisher_get_capacity
        zext_declare_declaration_listener zext_liveliness_get zext_declare_subscriber
        zext_declare_queryable zext_declare_querier zext_liveliness_declare_token
        zext_liveliness_declare_subscriber zext_declare_keyexpr zext_session_hold_transmit
        zext_interface_session_facts zext_interface_admits_histories
        zext_interface_admits_transfers zext_interface_admits_bindings
        zext_interface_declare_history_queryable
    ";

    /// The headers that declare wz's functions.
    const HEADERS: &[&str] = &[
        include_str!("../../wz-capi-port/include/zext/behaviours.h"),
        include_str!("../../wz-capi-port/include/zext/e2e.h"),
        include_str!("../../wz-capi-port/include/zext/links.h"),
        include_str!("../../wz-capi-port/include/zext/memory.h"),
        include_str!("../../wz-capi-port/include/zext/node.h"),
        include_str!("../../wz-capi-port/include/zext/publication.h"),
        include_str!("../../wz-capi-port/include/zext/replay.h"),
        include_str!("../../wz-capi-port/include/zext/routing.h"),
        include_str!("../../wz-capi-port/include/zext/session.h"),
        include_str!("../../wz-capi-port/include/zext/transfer.h"),
        include_str!("../../wz-capi-port/include/zext/transfer_endpoint.h"),
        include_str!("../../wz-capi-port/include/zext_spi.h"),
        include_str!("../../wz-capi-port/include/zext_testing.h"),
    ];

    /// `header` without its block comments.
    fn code_of(header: &str) -> String {
        header
            .split("/*")
            .enumerate()
            .map(|(at, part)| match part.split_once("*/") {
                Some((_, code)) if at > 0 => code,
                _ if at == 0 => part,
                _ => "",
            })
            .collect()
    }

    /// The name of each function the headers declare that takes a session or an entity of one.
    fn session_functions() -> std::collections::BTreeSet<String> {
        let mut names = std::collections::BTreeSet::new();
        for header in HEADERS {
            for declaration in code_of(header).split("ZEXT_API").skip(1) {
                let declaration = declaration.split(';').next().unwrap_or_default();
                let takes = [
                    "z_loaned_session_t",
                    "z_owned_session_t",
                    "z_loaned_publisher_t",
                    "z_loaned_querier_t",
                ]
                .iter()
                .any(|of| declaration.contains(of));
                let name = declaration
                    .split_once("ZEXT_CALL")
                    .and_then(|(_, rest)| rest.split('(').next())
                    .map(|name| name.trim().trim_start_matches('*').to_owned());
                match name {
                    Some(name) if takes && !name.is_empty() => {
                        names.insert(name);
                    }
                    _ => {}
                }
            }
        }
        names
    }

    /// A function stays on the list it is on: a name added later takes none of these.
    ///
    /// Every wz function that takes a session is classified: one more is refused here until it is
    /// said to ask for a behaviour or to belong to every session. Turned red by a function a
    /// header declares and neither list names, or a listed name no header declares.
    #[test]
    fn every_function_on_a_session_is_classified() {
        let every: std::collections::BTreeSet<String> = FUNCTIONS_OF_EVERY_SESSION
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let asking: std::collections::BTreeSet<String> = ASKING_FUNCTIONS
            .iter()
            .map(|(name, _)| (*name).to_owned())
            .collect();
        assert!(every.is_disjoint(&asking), "one list each");
        let listed: std::collections::BTreeSet<String> = every.union(&asking).cloned().collect();
        assert_eq!(session_functions(), listed);
    }

    /// The policies whose value asks for a behaviour, judged at the open.
    const ASKING_POLICIES: &[(&str, usize)] = &[
        ("concurrent-reads", CONCURRENT_READS),
        ("lease-beside-read", CONCURRENT_READS),
        ("link-admission", ADMISSION),
        ("interest-answer", ADMISSION),
        ("link-takeover", ADMISSION),
        ("key-wire-form", KEY_FORMS),
        ("group-key-form", KEY_FORMS),
        ("key-set", KEY_FORMS),
        ("entity-link-restriction", LINK_SETS),
        ("targeted-query", ADDRESSED),
        ("targeted-publication", ADDRESSED),
    ];

    /// Every other policy: how a session does what every session does, or how a behaviour does
    /// what it does once it is named.
    const POLICIES_OF_EVERY_SESSION: &str = "
        multicast-loopback tcp-keepalive udp-interface-bind tx-no-progress-deadline
        tx-expiry-keeps-session callback-reply-waits send-without-link
        declaration-sync-pacing declaration-sync-final-in-burst datagram-fragment-pacing
        multicast-link-requires-iface listen-port-zero reliable-gap-reconnect
        publisher-admission-retry multi-route-atomic-tx entity-timestamp-opt-in
        reply-auto-timestamp subscriber-overload sn-resolution join-sn-resolution
        open-initial-sn droppable supervision-after-expiry e2e-supervision-notify
        replay-reply-shape replay-serve-holds-sends replay-live-before-answer
        event-ring-full clock-quality-stamping routing-face-drive routing-table-sharing
        reassembly-pool-overflow fragment-first-after-gap link-tie-order crossing-links
        query-unanswerable-final zid-derivation handshake-stray-message handshake-cookie
        declaration-sync-timeout key-declaration-demand held-publish-drop
        write-filter-scope querier-matching-includes aggregate-filter-match
        multicast-declarations local-subscriber local-queryable
        advanced-source-retention advanced-node-clock advanced-time-grammar
        scout-group-socket scout-wildcard-ask scout-multicast-interfaces
        scout-rx-verdicts scouting-ext-read-past tx-fragment-credit peer-drop-told
        tx-held-wait dial-address-reader handshake-sieve interest-future
        repeated-current-interest lookup-after-loss reconnect
        client-connect-holds-endpoint peer-close-is-final loss-close
        listen-in-background accept-pending-close query-replies-with-final
        reassembly-router multicast-send-hold group-tx-coalesce connect-joins-group
        group-link-once govern-multicast handshake-regions ext-body-rules
        tls-material-at-link tls-empty-roots-refused declare-qos-ext consolidation-tie
        keyexpr-canonical-only router-declared-key redeclared-key-announce reply-err-key
        reply-err-qos unwritable-reply request-target liveliness-interest-qos
        closed-entity-key liveliness-interest-keyexprs declared-key-announce
        declared-key-retire retraction-naming entity-key-declaration close-tells-peers
        datagram-close-tag close-confirm get-tells-cut-short
        initial-final-every-peer-link initial-push-interest-id initial-push-remote
        link-refusal establishment-failure link-activation endpoint-pair-rule
        known-peer-mismatch group-join-rule peer-asks-peers-entities
        peer-ends-asks-on-peers keep-alive-pace token-end-on-link-loss
    ";

    /// Every policy of the library is classified: one more is refused here until it is said to ask
    /// for a behaviour or not. Turned red by a policy neither list names.
    #[test]
    fn every_policy_is_classified() {
        let every: Vec<&str> = POLICIES_OF_EVERY_SESSION.split_whitespace().collect();
        for policy in &wz_session_core::policy::POLICIES {
            let id = policy.id();
            let asks = ASKING_POLICIES.iter().any(|(name, _)| *name == id);
            assert!(
                asks != every.contains(&id),
                "the policy {id} is in one list of the two"
            );
        }
    }

    /// Every behaviour the build carries is asked for by a path of its own, judged at the open or
    /// refused by a call, so that none is used unnamed. Turned red by a behaviour with no path, a
    /// path that no longer asks, or a call that no longer refuses.
    #[cfg(all(feature = "peer", feature = "config-policy"))]
    #[test]
    fn every_behaviour_of_the_build_is_asked_for_by_a_path_of_its_own() {
        let mut covered = judged_paths() | called_paths();
        // What a build has no path of is nothing a program can use.
        let mut without = |number: usize, reachable: bool| {
            if !reachable {
                covered |= 1 << number;
            }
        };
        without(CONCURRENT_READS, cfg!(feature = "concurrent-reads"));
        without(
            HISTORIES,
            cfg!(any(feature = "advanced", feature = "replay-cache")),
        );
        without(PROTECTED_SAMPLES, cfg!(feature = "config-e2e"));
        without(
            TRANSFERS,
            cfg!(any(
                feature = "transfer-sender",
                feature = "segment-sender",
                feature = "publication-fallback"
            )),
        );
        without(
            RECORDS,
            cfg!(any(
                feature = "session-counts",
                feature = "send-wait",
                feature = "link-event-cause"
            )),
        );
        without(LINK_RULES, cfg!(feature = "link-settings"));
        without(GOSSIP, cfg!(feature = "gossip"));
        without(ADMISSION, cfg!(feature = "link-admission"));
        without(KEY_FORMS, cfg!(feature = "key-wire-forms"));
        without(LINK_SETS, cfg!(feature = "switch-doors"));
        for (number, name) in NAMES.iter().enumerate() {
            assert!(
                BUILT & !covered & (1 << number) == 0,
                "no path asks for {name:?}"
            );
        }
    }

    /// The behaviours asked for by what a config or options state, each shown to be.
    #[cfg(all(feature = "peer", feature = "config-policy"))]
    fn judged_paths() -> u32 {
        let mut covered = 0;
        let mut asks = |number: usize, asked: Asked| {
            assert!(
                asked.0[number].is_some(),
                "{:?} is not asked for",
                NAMES[number]
            );
            covered |= 1 << number;
        };
        let links = [
            ("tcp/127.0.0.1:1", DIAL_TCP, LISTEN_TCP),
            ("udp/127.0.0.1:1", DIAL_UDP, LISTEN_UDP),
            ("tls/127.0.0.1:1", DIAL_TLS, LISTEN_TLS),
            ("ws/127.0.0.1:1", DIAL_WS, LISTEN_WS),
            (
                "serial//dev/wz-none#baudrate=115200",
                DIAL_SERIAL,
                LISTEN_SERIAL,
            ),
            ("unixpipe//tmp/wz-none", DIAL_UNIXPIPE, LISTEN_UNIXPIPE),
            ("quic/127.0.0.1:1", DIAL_QUIC, LISTEN_QUIC),
            #[cfg(feature = "link-dtls")]
            ("dtls/127.0.0.1:1", DIAL_DTLS, LISTEN_DTLS),
            #[cfg(feature = "link-dtls")]
            ("tls/127.0.0.1:1#transport=dtls", DIAL_DTLS, LISTEN_DTLS),
        ];
        for (locator, dial, listen) in links {
            for (key, number) in [(Z_CONFIG_CONNECT_KEY, dial), (Z_CONFIG_LISTEN_KEY, listen)] {
                if BUILT & (1 << number) != 0 {
                    asks(number, asked_of(config(&[(key, locator)]), None));
                }
            }
        }
        let peer = (Z_CONFIG_MODE_KEY, "peer");
        if BUILT & (1 << GROUPS) != 0 {
            let group = (Z_CONFIG_LISTEN_KEY, "udp/224.0.0.224:7447#iface=lo");
            asks(GROUPS, asked_of(config(&[peer, group]), None));
        }
        #[cfg(any(feature = "scout", feature = "scout-mcu"))]
        asks(SCOUTING, asked_of(config(&[]), None));
        #[cfg(feature = "gossip")]
        asks(GOSSIP, asked_of(config(&[peer]), None));
        #[cfg(feature = "link-tls-psk")]
        asks(
            PRE_SHARED_KEYS,
            asked_of(
                config(&[(
                    Z_CONFIG_CONNECT_KEY,
                    "tls/127.0.0.1:1#psk=0a0b;psk_identity=n",
                )]),
                None,
            ),
        );
        #[cfg(feature = "admin-space")]
        {
            let mut options = core::mem::MaybeUninit::<z_open_options_t>::uninit();
            // SAFETY: the defaults are written whole into this frame's block.
            let mut options = unsafe {
                crate::session::z_open_options_default(options.as_mut_ptr());
                options.assume_init()
            };
            options.auto_start_admin_space = true;
            asks(ADMIN_SPACE, asked_of(config(&[]), Some(&options)));
        }
        for (number, policy, value, built) in [
            (
                CONCURRENT_READS,
                c"concurrent-reads",
                c"on",
                cfg!(feature = "concurrent-reads"),
            ),
            (
                ADMISSION,
                c"link-admission",
                c"on",
                cfg!(feature = "link-admission"),
            ),
            (
                ADMISSION,
                c"interest-answer",
                c"on",
                cfg!(feature = "interest-answer"),
            ),
            (
                KEY_FORMS,
                c"key-wire-form",
                c"shared",
                cfg!(feature = "key-wire-forms"),
            ),
            (
                LINK_SETS,
                c"entity-link-restriction",
                c"on",
                cfg!(feature = "switch-doors"),
            ),
            (ADDRESSED, c"targeted-query", c"on", true),
            (ADDRESSED, c"targeted-publication", c"on", true),
        ] {
            if !built {
                continue;
            }
            let mut owned = config(&[]);
            // SAFETY: a live loaned config and C strings.
            let stated = unsafe {
                crate::config_policy::zext_config_set_policy(
                    z_config_loan_mut(&mut owned),
                    policy.as_ptr(),
                    value.as_ptr(),
                )
            };
            assert_eq!(stated, Z_OK, "the build takes {policy:?} {value:?}");
            asks(number, asked_of(owned, None));
        }
        #[cfg(feature = "link-settings")]
        {
            let mut owned = config(&[]);
            // SAFETY: all zeroes state nothing of a link but the size.
            let mut settings: crate::link_settings::zext_link_settings_t =
                unsafe { core::mem::zeroed() };
            settings.struct_size = core::mem::size_of_val(&settings);
            settings.lease_ms = 4000;
            // SAFETY: a live loaned config, a C string and a struct of its size.
            let stated = unsafe {
                crate::link_settings::zext_config_set_link_settings(
                    z_config_loan_mut(&mut owned),
                    c"tcp/127.0.0.1:1".as_ptr(),
                    &settings,
                )
            };
            assert_eq!(stated, Z_OK);
            asks(LINK_RULES, asked_of(owned, None));
        }
        #[cfg(feature = "config-e2e")]
        {
            let document = CString::new(format!(
                "{{ zext: {{ e2e: {{ node: 'dst', catalog: {} }} }} }}",
                crate::config_e2e::SYNTHETIC_CATALOG
            ))
            .unwrap();
            asks(PROTECTED_SAMPLES, asked_of(of_document(&document), None));
        }
        #[cfg(all(feature = "app-transport", feature = "config-document"))]
        asks(
            PROGRAM_TRANSPORT,
            asked_of(
                of_document(c"{ zext: { transport: \"application\" } }"),
                None,
            ),
        );
        covered
    }

    #[cfg(all(
        feature = "peer",
        feature = "config-policy",
        feature = "config-document"
    ))]
    fn of_document(document: &CStr) -> z_owned_config_t {
        let mut owned = config(&[]);
        // SAFETY: a live loaned config and a live string.
        let applied = unsafe {
            crate::config_policy::zext_config_apply_document(
                z_config_loan_mut(&mut owned),
                document.as_ptr(),
            )
        };
        assert_eq!(applied, Z_OK);
        owned
    }

    /// The behaviours a call on the session asks for: each call is made of a session opened
    /// without them, which refuses it, and of one every behaviour is named to, which does not
    /// refuse it as unnamed.
    #[cfg(all(feature = "peer", feature = "config-policy"))]
    fn called_paths() -> u32 {
        let mut covered = 0;
        #[cfg(feature = "link-tcp")]
        for (named, refused) in [
            (
                vec![zext_behaviour_listen_tcp(), zext_behaviour_gossip()],
                true,
            ),
            (all_but(None), false),
        ] {
            let mut session = no_session();
            let code = crate::session::on_a_kept_port(|endpoint| {
                // What the build's defaults ask for at the open is named too, or it is refused.
                let mut owned =
                    config(&[(Z_CONFIG_MODE_KEY, "peer"), (Z_CONFIG_LISTEN_KEY, endpoint)]);
                let mut named = named.clone();
                if cfg!(feature = "lease-beside-read") {
                    named.extend(all_but(None).into_iter().skip(CONCURRENT_READS).take(1));
                }
                // SAFETY: live locals, a moved config and behaviours of this library's type.
                unsafe {
                    zext_open_named(
                        &mut session,
                        z_config_move(&mut owned),
                        named.as_ptr(),
                        named.len(),
                        core::ptr::null(),
                        core::ptr::null(),
                        core::ptr::null_mut(),
                    )
                }
            });
            assert_eq!(code, Z_OK);
            // SAFETY: the session is loaned while it is open and dropped once.
            unsafe {
                for (number, door, answer) in calls(crate::session::z_session_loan(&session)) {
                    assert_eq!(
                        answer == ZEXT_ERR_BEHAVIOUR_UNNAMED,
                        refused,
                        "{door}: {answer}"
                    );
                    covered |= 1 << number;
                }
                crate::session::z_session_drop(crate::session::z_session_move(&mut session));
            }
        }
        covered
    }

    /// Each call that asks for a behaviour, made of the session `zs`, with its answer.
    ///
    /// # Safety
    /// `zs` is a live loaned session.
    #[cfg(all(feature = "peer", feature = "config-policy", feature = "link-tcp"))]
    unsafe fn calls(zs: *const z_loaned_session_t) -> Vec<(usize, &'static str, ZResult)> {
        #[allow(unused_mut)]
        let mut calls: Vec<(usize, &'static str, ZResult)> = Vec::new();
        #[allow(unused_variables)]
        let key = crate::abi::z_loaned_keyexpr_t::borrowed("demo/od".as_ptr(), "demo/od".len());
        #[cfg(feature = "advanced")]
        {
            let mut publisher = crate::advanced::ze_owned_advanced_publisher_t::null_value();
            let code = crate::advanced::ze_declare_advanced_publisher(
                zs,
                &mut publisher,
                &key,
                core::ptr::null(),
            );
            calls.push((HISTORIES, "ze_declare_advanced_publisher", code));
            if code == Z_OK {
                crate::advanced::ze_undeclare_advanced_publisher(
                    crate::advanced::ze_advanced_publisher_move(&mut publisher),
                );
            }
            let drops = core::sync::atomic::AtomicUsize::new(0);
            let mut closure = crate::open_declared::tests::counted_closure(&drops);
            let mut subscriber = core::mem::zeroed();
            let code = crate::advanced::ze_declare_advanced_subscriber(
                zs,
                &mut subscriber,
                &key,
                crate::pubsub::z_closure_sample_move(&mut closure),
                core::ptr::null_mut(),
            );
            calls.push((HISTORIES, "ze_declare_advanced_subscriber", code));
            if code == Z_OK {
                crate::advanced::ze_undeclare_advanced_subscriber(
                    crate::advanced::ze_advanced_subscriber_move(&mut subscriber),
                );
            }
        }
        #[cfg(feature = "replay-cache")]
        calls.push((
            HISTORIES,
            "zext_replay_publisher_new_in",
            crate::e2e::replay_facts(zs).map_or_else(|code| code, |_| Z_OK),
        ));
        #[cfg(feature = "session-counts")]
        {
            let mut counts: crate::session_counts::zext_session_counts_t = core::mem::zeroed();
            counts.struct_size = core::mem::size_of_val(&counts);
            calls.push((
                RECORDS,
                "zext_session_get_counts",
                crate::session_counts::zext_session_get_counts(zs, &mut counts),
            ));
        }
        #[cfg(feature = "send-wait")]
        {
            let mut options: crate::send_wait::zext_send_wait_options_t = core::mem::zeroed();
            options.struct_size = core::mem::size_of_val(&options);
            calls.push((
                RECORDS,
                "zext_session_send_wait",
                crate::send_wait::zext_session_send_wait(zs, &options, core::ptr::null_mut()),
            ));
        }
        #[cfg(feature = "link-event-cause")]
        {
            let mut listener = core::mem::zeroed();
            let code = crate::connectivity::zext_declare_link_events_listener(
                zs,
                &mut listener,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            );
            calls.push((RECORDS, "zext_declare_link_events_listener", code));
        }
        #[cfg(feature = "admin-space")]
        calls.push((
            ADMIN_SPACE,
            "zp_start_admin_space",
            crate::admin_space::zp_start_admin_space(zs.cast_mut()),
        ));
        #[cfg(any(
            feature = "transfer-sender",
            feature = "segment-sender",
            feature = "publication-fallback"
        ))]
        {
            let mut publisher: crate::pubsub::z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                crate::pubsub::z_declare_publisher(zs, &mut publisher, &key, core::ptr::null()),
                Z_OK
            );
            let on = crate::pubsub::z_publisher_loan(&publisher);
            #[cfg(feature = "segment-sender")]
            calls.push((
                TRANSFERS,
                "zext_segment_sender_put",
                crate::segment_sender::zext_segment_sender_put(
                    core::ptr::null(),
                    on,
                    core::ptr::null(),
                    0,
                    0,
                    core::ptr::null(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                ),
            ));
            #[cfg(feature = "transfer-sender")]
            calls.push((
                TRANSFERS,
                "zext_transfer_sender_put",
                crate::transfer_sender::zext_transfer_sender_put(
                    core::ptr::null(),
                    on,
                    core::ptr::null(),
                    0,
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                ),
            ));
            #[cfg(feature = "publication-fallback")]
            {
                let mut report: crate::link_report::zext_link_report_t = core::mem::zeroed();
                report.struct_size = core::mem::size_of_val(&report);
                let ext = crate::publication::zext_publisher_put_options_t {
                    link_report: &mut report,
                    ..Default::default()
                };
                let mut payload = crate::abi::z_owned_bytes_t::null_value();
                assert_eq!(
                    crate::bytes::z_bytes_copy_from_buf(&mut payload, b"x".as_ptr(), 1),
                    Z_OK
                );
                calls.push((
                    LINK_RULES,
                    "zext_publisher_put",
                    crate::publication::zext_publisher_put(
                        on,
                        crate::bytes::z_bytes_move(&mut payload),
                        core::ptr::null(),
                        &ext,
                    ),
                ));
            }
            crate::pubsub::z_publisher_drop(crate::pubsub::z_publisher_move(&mut publisher));
        }
        #[cfg(feature = "link-report")]
        {
            let mut report: crate::link_report::zext_link_report_t = core::mem::zeroed();
            report.struct_size = core::mem::size_of_val(&report);
            let ext = crate::get_end::zext_get_options_t {
                link_report: &mut report,
                ..Default::default()
            };
            // A get is judged once it has its callback.
            let mut owned: crate::get::z_owned_closure_reply_t = core::mem::zeroed();
            assert_eq!(
                crate::get::z_closure_reply(&mut owned, None, None, core::ptr::null_mut()),
                Z_OK
            );
            calls.push((
                LINK_RULES,
                "zext_get",
                crate::get_end::zext_get(
                    zs,
                    &key,
                    core::ptr::null(),
                    crate::get::z_closure_reply_move(&mut owned),
                    core::ptr::null_mut(),
                    &ext,
                ),
            ));
        }
        #[cfg(all(
            feature = "transfer-endpoint",
            feature = "publication-fallback",
            feature = "face-send-places",
            feature = "link-peer",
            feature = "connectivity"
        ))]
        calls.push((
            TRANSFERS,
            "zext_transfer_endpoint_bind",
            crate::ext_interface::zext_interface_admits_bindings(zs),
        ));
        #[cfg(feature = "publication-fallback")]
        {
            let mut report: crate::link_report::zext_link_report_t = core::mem::zeroed();
            report.struct_size = core::mem::size_of_val(&report);
            let ext = crate::publication::zext_put_options_t {
                link_report: &mut report,
                ..Default::default()
            };
            let mut payload = crate::abi::z_owned_bytes_t::null_value();
            assert_eq!(
                crate::bytes::z_bytes_copy_from_buf(&mut payload, b"x".as_ptr(), 1),
                Z_OK
            );
            calls.push((
                LINK_RULES,
                "zext_put",
                crate::publication::zext_put(
                    zs,
                    &key,
                    crate::bytes::z_bytes_move(&mut payload),
                    core::ptr::null(),
                    &ext,
                ),
            ));
        }
        calls
    }
}
