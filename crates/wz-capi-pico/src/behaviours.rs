// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session opened with the behaviours the program names (`zext_open_named`,
//! `zext/behaviours.h`): a config that asks for one it did not name is refused by that behaviour's
//! name before anything is bound, dialled or joined.
//!
//! This is the refusal alone. Each behaviour is answered by a function of its own and holds nothing
//! but its number, so no table here refers to code; the code of a behaviour left unnamed is linked
//! all the same, as the open behind this door is `zext_open`.

use core::ffi::CStr;

use wz_session_core::endpoint::{read_endpoint, Scheme};
use wz_session_core::group_locator::UdpLink;

use crate::abi::z_moved_config_t;
use crate::config::{ConfigState, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY};
use crate::open_declared::{forgo_open, zext_open, zext_open_options_t};
use crate::result::{ZResult, ZEXT_ERR_BEHAVIOUR_UNNAMED, Z_EINVAL, Z_ERR_NULL, Z_OK};
use crate::session::{group_opened, listened_link, z_open_options_t, z_owned_session_t};
use crate::sized::Out;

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
const COUNT: usize = 14;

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
}

/// One function for each behaviour, declared where the build carries it.
macro_rules! behaviour {
    ($(#[$gate:meta])* $function:ident, $number:ident) => {
        /// The behaviour of this name (`zext/behaviours.h`), the same on every call.
        $(#[$gate])*
        #[no_mangle]
        pub extern "C" fn $function() -> *const zext_behaviour_t {
            static NAMED: zext_behaviour_t = zext_behaviour_t { number: $number };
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

/// The behaviour that dials a locator of `scheme`, or none: a scheme with no behaviour of its own
/// is left to the open.
fn dials(scheme: Scheme) -> Option<usize> {
    match scheme {
        Scheme::Tcp => Some(DIAL_TCP),
        Scheme::Udp => Some(DIAL_UDP),
        Scheme::Tls => Some(DIAL_TLS),
        #[cfg(wz_core_dtls)]
        Scheme::Dtls => Some(DIAL_DTLS),
        Scheme::Ws => Some(DIAL_WS),
        Scheme::Serial => Some(DIAL_SERIAL),
        _ => None,
    }
}

/// Everything `cfg` states that asks for a behaviour.
fn asked_by(cfg: &ConfigState) -> Asked {
    let mut asked = Asked::default();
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
        } else if let Some(number) = dials(read_endpoint(locator).scheme) {
            asked.ask(number, c"Z_CONFIG_CONNECT_KEY");
        }
    }
    for locator in cfg.values(Z_CONFIG_LISTEN_KEY).iter() {
        if matches!(
            listened_link(locator),
            Some(UdpLink::Group | UdpLink::UnpinnedGroup)
        ) {
            asked.ask(GROUPS, c"Z_CONFIG_LISTEN_KEY");
        } else if let Some(number) = dials(read_endpoint(locator).scheme) {
            // The listen behaviours lie in the order of the dial ones, past them.
            asked.ask(number.saturating_add(LISTEN_TCP), c"Z_CONFIG_LISTEN_KEY");
        }
    }
    #[cfg(feature = "session-groups")]
    if crate::session_groups::states_a_row(cfg) {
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
    asked
}

/// The set of the `count` behaviours at `behaviours`.
///
/// # Safety
/// `behaviours` is null or `count` pointers, each null or one a function of this library answered.
unsafe fn named(behaviours: *const *const zext_behaviour_t, count: usize) -> Result<u32, ZResult> {
    if count == 0 {
        return Ok(0);
    }
    if behaviours.is_null() {
        return Err(Z_ERR_NULL);
    }
    let mut named = 0;
    for at in 0..count {
        let behaviour = behaviours.add(at).read().as_ref().ok_or(Z_EINVAL)?;
        named |= 1 << behaviour.number;
    }
    Ok(named)
}

/// Judge what `config` asks against the behaviours named, writing `refused` where there is one.
///
/// # Safety
/// As [`zext_open_named`]'s.
unsafe fn judged(
    config: *const z_moved_config_t,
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
    let named = named(behaviours, count)?;
    // A null config, or one that holds nothing, is the open's to refuse.
    let Some(cfg) = config
        .as_ref()
        .and_then(|config| (config._this.handle as *const ConfigState).as_ref())
    else {
        return Ok(());
    };
    let Some((name, by)) = asked_by(cfg).unnamed(named) else {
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
    let judgment = crate::ffi::guarded(|| {
        let _told = crate::ffi::HandsOn;
        match judged(config, behaviours, behaviour_count, refused) {
            Ok(()) => Z_OK,
            Err(code) => {
                forgo_open(session, config, ext);
                code
            }
        }
    });
    if judgment != Z_OK {
        return judgment;
    }
    zext_open(session, config, options, ext)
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
            Ok(()) => judged(config, behaviours, behaviour_count, refused),
            Err(code) => {
                judged(core::ptr::null(), behaviours, behaviour_count, refused).and(Err(code))
            }
        };
        match judged {
            Ok(()) => crate::ffi::step(|| zext_open(session, config, options, ext)),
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
        let cases: [(&[(u8, &str)], *const zext_behaviour_t); 2] = [
            (
                &[(Z_CONFIG_CONNECT_KEY, DIALLED)],
                zext_behaviour_dial_tcp(),
            ),
            (
                &[
                    (Z_CONFIG_MODE_KEY, "peer"),
                    (Z_CONFIG_LISTEN_KEY, "tcp/127.0.0.1:0"),
                ],
                zext_behaviour_listen_tcp(),
            ),
        ];
        for (entries, behaviour) in cases {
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
            assert_eq!(open(entries, &[behaviour]), (unchanged, None, None));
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
        ];
        for (locator, scheme, carried, listens) in links {
            if !carried {
                continue;
            }
            assert_eq!(
                open(&[(Z_CONFIG_CONNECT_KEY, locator)], &[]).1,
                Some(format!("dial-{scheme}").as_str()),
                "{locator}"
            );
            if listens {
                let heard = [(Z_CONFIG_MODE_KEY, "peer"), (Z_CONFIG_LISTEN_KEY, locator)];
                assert_eq!(
                    open(&heard, &[]).1,
                    Some(format!("listen-{scheme}").as_str()),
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
}
