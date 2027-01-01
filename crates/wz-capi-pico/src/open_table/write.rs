// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A config written into a table.
//!
//! Every member a config has is named here, so one it gains is refused by the compiler until a table
//! holds it or this says why it does not. What is written is what stands: a statement another replaced
//! is not. What the config is handed for the length of a program (its transport, its time, its entropy
//! and its memory) is the device's to bring.

use alloc::vec::Vec;

use super::frame::{Out, Part, Put, ASKS_TRANSPORT, ASKS_VALUES};
use super::values::{is_a_value, place_of};
use crate::config::{
    ConfigState, MULTICAST_LOCATOR_KEY, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY, Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY,
    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
};
#[cfg(any(
    feature = "key-wire-forms",
    feature = "link-settings",
    feature = "session-groups"
))]
use crate::config_beside::Beside;
use crate::protections::PASSWORD_KEY;
use crate::result::{ZResult, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_SYSTEM_OUT_OF_MEMORY};
use wz_session_core::endpoint::ShownEndpoint;
use wz_session_core::limit_binding::LimitValue;
use wz_session_core::policy_document::DocumentTransport;

/// The table of what `state` states, with `flags` beside what it asks: `Z_ERR_CONFIG_INVALID_VALUE`
/// for a config that states a secret, and `Z_ERR_SYSTEM_OUT_OF_MEMORY` where the heap has no room.
pub(crate) fn table_of(state: &ConfigState, flags: u32) -> Result<Vec<u8>, ZResult> {
    let mut out = Out::new();
    write_config(state, &mut out)?;
    judge(state, &out)?;
    out.made(flags).ok_or(NO_ROOM)
}

const NO_ROOM: ZResult = Z_ERR_SYSTEM_OUT_OF_MEMORY;

/// What an open refuses `state` for, by the open's own reading, but for what only the device brings:
/// its values, its transport, its own address and its files.
fn judge(state: &ConfigState, out: &Out) -> Result<(), ZResult> {
    use crate::session::OpenRefused;
    if out.asks(ASKS_VALUES) {
        return Ok(());
    }
    let mut stated = crate::config_limits::Stated::OPENING;
    let open = crate::session::open_config(state);
    let mut endpoints = crate::session::ReadEndpoints::unread();
    match crate::session::read_open(state, &open, &mut endpoints, stated.at()).err() {
        None | Some(OpenRefused::NoOwnedAddress) => Ok(()),
        #[cfg(feature = "app-transport")]
        Some(OpenRefused::NoTransport(_)) => Ok(()),
        #[cfg(any(
            feature = "tls-mbedtls",
            feature = "transport-link-tls",
            feature = "transport-link-quic"
        ))]
        Some(OpenRefused::TlsMaterial(_)) => Ok(()),
        Some(refused) => Err(refused.code()),
    }
}

/// Refuses a secret a table would hold: `what` names where the config states it.
#[cold]
#[inline(never)]
fn secret(what: core::fmt::Arguments<'_>) -> ZResult {
    wz_session_core::diag_error!(
        "no open table is made: {what} is a secret, which a device brings (${{device:NAME}})"
    );
    Z_ERR_CONFIG_INVALID_VALUE
}

/// Which of a text a table holds, or would, is a secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Secret {
    /// None of it.
    None,
    /// A value within it, which `ShownEndpoint` hides.
    Within,
    /// All of it.
    Whole,
}

/// What of `text`, the value of `key` or a locator of no key, is a secret and not a value of the
/// device's. The one rule of what no table is made of, and of what a table's text does not show.
pub(super) fn secret_of(key: Option<u8>, text: &str) -> Secret {
    let whole = match key {
        Some(
            PASSWORD_KEY
            | Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY
            | Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY,
        ) => !is_a_value(text),
        // The path of a file, where a program may have written the key itself.
        Some(Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY | Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_KEY) => {
            place_of(text, "-----BEGIN").is_some()
        }
        Some(Z_CONFIG_CONNECT_KEY | Z_CONFIG_LISTEN_KEY | MULTICAST_LOCATOR_KEY) | None => {
            let mut hidden = ShownEndpoint(text).hidden_values();
            return if hidden.all(is_a_value) {
                Secret::None
            } else {
                Secret::Within
            };
        }
        Some(_) => false,
    };
    if whole {
        Secret::Whole
    } else {
        Secret::None
    }
}

/// `text`, the value of `key` or a locator of no key, once none of it is a secret.
fn no_secret(key: Option<u8>, text: &str) -> Result<(), ZResult> {
    match (secret_of(key, text), key) {
        (Secret::None, _) => Ok(()),
        (Secret::Whole, Some(key)) => Err(secret(format_args!("the value of the key {key:#04x}"))),
        _ => Err(secret(format_args!("a value in {}", ShownEndpoint(text)))),
    }
}

/// The bytes `rows` are.
///
/// # Safety
/// `T` has no byte between or after its members that no value of it writes.
#[cfg(any(feature = "key-set-closed", feature = "peer-slots"))]
unsafe fn bytes_of<T>(rows: &[T]) -> &[u8] {
    // SAFETY: the caller's: each byte of the rows is one a value wrote.
    unsafe { core::slice::from_raw_parts(rows.as_ptr().cast(), core::mem::size_of_val(rows)) }
}

/// The members `settings` states, a row each.
#[cfg(feature = "link-settings")]
fn members(out: &mut Out, settings: &wz_session_core::link_settings::LinkSettings) {
    for (number, value) in settings.numbered() {
        out.row(&[Put::Word(number.into()), Put::Long(value)]);
    }
}

pub(super) fn write_config(state: &ConfigState, out: &mut Out) -> Result<(), ZResult> {
    let ConfigState {
        policies,
        #[cfg(feature = "app-transport")]
        transport,
        #[cfg(any(
            feature = "key-wire-forms",
            feature = "link-settings",
            feature = "session-groups"
        ))]
            beside: _,
        #[cfg(feature = "time-base")]
            time_base: _,
        #[cfg(feature = "entropy-source")]
            entropy: _,
        #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
        drive,
        #[cfg(feature = "entity-link-table")]
        link_sets,
        #[cfg(feature = "key-set-closed")]
        key_set,
        #[cfg(feature = "peer-slots")]
        peer_slots,
        #[cfg(feature = "object-pool-region")]
            region: _,
        #[cfg(feature = "listen-set")]
        listen_shares,
        made_of_null,
        entries: _,
    } = state;
    #[cfg(any(
        feature = "key-wire-forms",
        feature = "link-settings",
        feature = "session-groups"
    ))]
    let nothing_beside = Beside::default();
    #[cfg(any(
        feature = "key-wire-forms",
        feature = "link-settings",
        feature = "session-groups"
    ))]
    let Beside {
        #[cfg(feature = "key-wire-forms")]
        key_ids,
        #[cfg(feature = "link-settings")]
        link_settings,
        #[cfg(feature = "session-groups")]
        groups,
        #[cfg(feature = "session-groups")]
        listed_groups,
    } = state.beside().unwrap_or(&nothing_beside);
    let stated = policies.view();
    #[cfg(feature = "key-wire-forms")]
    let key_ids = {
        let document = stated.key_ids.try_copy().map_err(|_| NO_ROOM)?;
        key_ids.over(document).map_err(|_| NO_ROOM)?
    };

    let asks_transport = stated.transport == Some(DocumentTransport::Application);
    #[cfg(feature = "app-transport")]
    let asks_transport = asks_transport || transport.is_some();
    if asks_transport {
        out.ask(ASKS_TRANSPORT);
    }

    out.part(Part::Profile, &|out| {
        if let Some(profile) = stated.profile {
            out.row(&[Put::Text(profile)]);
        }
    });
    out.part(Part::Policies, &|out| {
        policies.each_policy(&mut |id, value| out.row(&[Put::Text(id), Put::Text(value)]));
    });
    out.part(Part::Limits, &|out| {
        for (id, value) in stated.limits.statements() {
            let (unbounded, number) = match value {
                LimitValue::Integer(number) => (0, number as u64),
                LimitValue::Unbounded => (1, 0),
            };
            out.row(&[Put::Text(id), Put::Word(unbounded), Put::Long(number)]);
        }
    });
    for key in 0..=u8::MAX {
        for value in state.values(key).iter() {
            no_secret(Some(key), value)?;
        }
    }
    out.part(Part::Keys, &|out| {
        for key in 0..=u8::MAX {
            for value in state.values(key).iter() {
                out.row(&[Put::Word(key.into()), Put::Filled(value)]);
            }
        }
    });
    out.part(Part::Transport, &|out| {
        if let Some(transport) = stated.transport {
            out.row(&[Put::Text(transport.id())]);
        }
    });
    out.part(Part::OwnedAddress, &|out| {
        if let Some(address) = &stated.owned_address {
            out.row(&[Put::Raw(address)]);
        }
    });
    out.part(Part::Waits, &|out| {
        let crate::session::StatedWaits {
            before_drop_us,
            drop_fragments_us,
            before_close_us,
        } = stated.waits;
        for (wait, us) in [
            (1, before_drop_us),
            (2, drop_fragments_us),
            (3, before_close_us),
        ] {
            if let Some(us) = us {
                out.row(&[Put::Word(wait), Put::Long(us)]);
            }
        }
    });
    #[cfg(feature = "gossip")]
    out.part(Part::Gossip, &|out| {
        stated
            .gossip
            .each_row(&mut |row| out.row(&row.map(Put::Word)));
    });
    out.part(Part::Protections, &|out| {
        stated.protections.each_row(&mut |what, within, name| {
            out.row(&[Put::Word(what), Put::Joined(within, name)]);
        });
    });
    #[cfg(feature = "key-wire-forms")]
    {
        #[cfg(feature = "shared-key-ids")]
        out.part(Part::KeyIds, &|out| {
            for (id, key) in key_ids.ids.iter().flat_map(|ids| ids.iter()) {
                out.row(&[Put::Word(id.into()), Put::Text(key)]);
            }
        });
        #[cfg(feature = "group-key-form")]
        out.part(Part::KeyHolders, &|out| {
            for zid in key_ids.holders.zids() {
                out.row(&[Put::Raw(&zid.to_le_bytes())]);
            }
        });
        for (locator, _) in &key_ids.links {
            no_secret(None, locator)?;
        }
        out.part(Part::KeyForms, &|out| {
            for (locator, form) in &key_ids.links {
                out.row(&[Put::Filled(locator), Put::Text(form.id())]);
            }
        });
    }
    #[cfg(feature = "link-settings")]
    {
        for (locator, _) in link_settings.links() {
            no_secret(None, locator)?;
        }
        for path in link_settings.paths() {
            path.members()
                .iter()
                .try_for_each(|link| no_secret(None, link))?;
        }
        out.part(Part::Links, &|out| {
            for (locator, settings) in link_settings.links() {
                out.row(&[
                    Put::Filled(locator),
                    Put::Rows(&|out| members(out, settings)),
                ]);
            }
        });
        out.part(Part::Nodes, &|out| {
            for (zid, settings) in link_settings.nodes() {
                out.row(&[Put::Raw(zid), Put::Rows(&|out| members(out, settings))]);
            }
        });
        out.part(Part::Paths, &|out| {
            for path in link_settings.paths() {
                write_path(out, path);
            }
        });
    }
    #[cfg(feature = "session-groups")]
    {
        use super::state::group_from;
        let rows = [
            (group_from::PROGRAM, groups.rows()),
            (group_from::DOCUMENT, stated.groups),
            (group_from::LISTENED, listed_groups.rows()),
        ];
        for group in rows.iter().flat_map(|(_, rows)| *rows) {
            no_secret(None, &group.endpoint)?;
        }
        out.part(Part::Groups, &|out| {
            for (from, rows) in rows {
                for crate::session_groups::GroupRow {
                    id,
                    endpoint,
                    options,
                } in rows
                {
                    let crate::session_groups::GroupOptions {
                        loopback,
                        members,
                        batch_bytes,
                    } = *options;
                    let loopback = crate::session_groups::loopback_code(loopback);
                    out.row(&[
                        Put::Word(from),
                        Put::Text(id.as_ref().map_or("", |id| id.as_str())),
                        Put::Filled(endpoint),
                        Put::Word(loopback.into()),
                        // Neither is ever 0 as stated.
                        Put::Word(members.unwrap_or(0).into()),
                        Put::Word(batch_bytes.unwrap_or(0).into()),
                    ]);
                }
            }
        });
    }
    #[cfg(feature = "entity-link-table")]
    out.part(Part::LinkSets, &|out| {
        // The sets the program lent replace the document's.
        if !link_sets.is_empty() {
            for set in link_sets.rows() {
                out.row(&[Put::Long(set.slots), Put::Rows(&|_| ())]);
            }
            return;
        }
        for set in stated.link_sets {
            #[cfg(feature = "named-link-sets")]
            let groups = &set.groups;
            let named = |out: &mut Out| {
                #[cfg(feature = "named-link-sets")]
                for group in groups {
                    out.row(&[Put::Text(group.as_str())]);
                }
                #[cfg(not(feature = "named-link-sets"))]
                let _ = out;
            };
            out.row(&[Put::Long(set.slots), Put::Rows(&named)]);
        }
    });
    #[cfg(feature = "key-set-closed")]
    if let Some(set) = key_set {
        if cfg!(target_endian = "big") {
            return Err(super::frame::absent(format_args!(
                "{}",
                Part::KeySet.says()
            )));
        }
        out.part(Part::KeySet, &|out| {
            let (text, ends, offsets, members, entities) = set.arrays();
            // SAFETY (each): a `u16`, a `u16` by another name, and a row of two bytes and a `u16` at
            // 2, none with a byte of no member's.
            let [ends, offsets] = [ends, offsets].map(|row| unsafe { bytes_of(row) });
            let members = unsafe { bytes_of(members) };
            let entities = unsafe { bytes_of(entities) };
            out.row(&[
                Put::Raw(text.as_bytes()),
                Put::Raw(ends),
                Put::Raw(offsets),
                Put::Raw(members),
                Put::Raw(entities),
            ]);
        });
    }
    #[cfg(feature = "peer-slots")]
    out.part(Part::PeerSlots, &|out| {
        if !peer_slots.is_empty() {
            // SAFETY: a row is bytes alone.
            out.row(&[Put::Raw(unsafe { bytes_of(peer_slots) })]);
        }
    });
    #[cfg(feature = "config-e2e")]
    out.part(Part::E2e, &|out| {
        if let Some(e2e) = stated.e2e {
            let (node, catalog) = e2e.stated();
            out.row(&[Put::Text(node), Put::Text(catalog)]);
        }
    });
    #[cfg(any(feature = "multi-thread", feature = "config-drive"))]
    out.part(Part::Drive, &|out| {
        if *drive == crate::drive_mode::Drive::Application {
            out.row(&[Put::Word(crate::drive_mode::ZEXT_DRIVE_APPLICATION.into())]);
        }
    });
    #[cfg(feature = "listen-set")]
    out.part(Part::ListenShares, &|out| {
        if !listen_shares.states_any() {
            return;
        }
        for at in 0..state.values(Z_CONFIG_LISTEN_KEY).count() {
            let share = listen_shares.share(at);
            // A row of no budget is of an entry of its own, which is how its reading takes it.
            let entry = match share.accept_pending {
                0 => at as u32,
                _ => share.entry.into(),
            };
            out.row(&[Put::Word(entry), Put::Word(share.accept_pending.into())]);
        }
    });
    out.part(Part::MadeOfNull, &|out| {
        if *made_of_null {
            out.row(&[Put::Word(1)]);
        }
    });
    Ok(())
}

/// `path` as its row.
#[cfg(feature = "link-settings")]
fn write_path(out: &mut Out, path: &wz_session_core::link_settings::LinkPath) {
    use super::state::path_task::{LEASE_APART, RECEIVE};
    let wz_session_core::link_settings::PathTasks {
        receive,
        lease_apart,
        dispatch_bytes,
        dispatch_events,
        dispatch_callbacks,
        dispatch_overload,
    } = path.tasks();
    let asked = [(receive, RECEIVE), (lease_apart, LEASE_APART)]
        .into_iter()
        .filter(|(asked, _)| *asked)
        .fold(0, |tasks, (_, task)| tasks | task);
    let bound = |of: Option<core::num::NonZeroUsize>| Put::Long(of.map_or(0, |of| of.get() as u64));
    out.row(&[
        Put::Text(path.name()),
        Put::Rows(&|out| {
            for link in path.members() {
                out.row(&[Put::Filled(link)]);
            }
        }),
        Put::Rows(&|out| members(out, &path.settings())),
        Put::Word(asked),
        bound(dispatch_bytes),
        bound(dispatch_events),
        bound(dispatch_callbacks),
        Put::Text(dispatch_overload.id()),
    ]);
}

#[cfg(all(test, feature = "peer-slots", feature = "key-set-closed"))]
mod tests {
    use super::*;
    use crate::open_table::door::zext_open_device_t;
    use crate::open_table::tests::{
        counted, joined, key_set, part, peer_slot, stated, table, words,
    };

    /// The rows a config borrows, of its key set and of its peers, are written as their bytes lie: the
    /// table made of the config is the one it borrows them of. Turned red by an array written short of
    /// its elements, or beside where they are.
    #[test]
    fn the_rows_a_config_borrows_are_written_as_they_lie() {
        let table = table(&[
            part(18, &[key_set()]),
            part(19, &[joined(&[counted(&peer_slot())])]),
        ]);
        let config = stated(&table, &zext_open_device_t::NOTHING).expect("both are taken");
        // As the rows lie, whether an open would take a config that states nothing beside them or not.
        let mut out = Out::new();
        write_config(config.state(), &mut out).expect("a config that states no secret");
        assert_eq!(words(out.made(0).expect("the heap has room")), table);
    }
}
