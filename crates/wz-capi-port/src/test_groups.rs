// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An in-memory network of multicast groups that the program's stacks of several sessions share,
//! for the tests of both engines (`test-groups`, a feature their test builds alone turn on). A
//! group link a member's stack opens is the group its locator names; a datagram sent on it is
//! handed to every other member joined to the same group, from that member's address, and to no
//! member of another group, as a host that reports where a datagram was sent hands it in.

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use wz_platform::os::{Mutex, MutexGuard};
use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, TransportHold};
use wz_session_core::program_storage::Loose;

/// One group link a member's stack opened.
struct Joined {
    member: u8,
    group: String,
    locator: String,
    link: LinkHandle,
    /// The member's transport, which holds this stack: it removes its rows before it goes
    /// (`Stack`'s drop), so a row names a transport whose storage stands.
    transport: Loose<AppTransport>,
}

/// The groups the members' stacks share.
#[derive(Default)]
pub struct Groups {
    joined: Mutex<Vec<Joined>>,
    /// The members whose datagrams reach no other.
    silenced: Mutex<Vec<u8>>,
}

/// The group a locator names: its text before the config span.
fn group_of(locator: &str) -> String {
    locator.split('#').next().unwrap_or(locator).to_owned()
}

/// The address the datagrams of `member` come from.
pub fn source(member: u8) -> String {
    format!("udp/192.0.2.{member}:7447")
}

impl Groups {
    fn joined(&self) -> MutexGuard<'_, Vec<Joined>> {
        self.joined.lock()
    }

    /// The locators `member`'s stack was asked to join and holds now, in the order it was asked.
    pub fn opened_by(&self, member: u8) -> Vec<String> {
        self.joined()
            .iter()
            .filter(|joined| joined.member == member)
            .map(|joined| joined.locator.clone())
            .collect()
    }

    /// From now on hand what `member` sends to no other member, which hears it as one gone silent:
    /// its stack answers each send as before.
    pub fn silence(&self, member: u8) {
        self.silenced.lock().push(member);
    }

    /// The transport of `member`'s stack on these groups: one the engine of a session opens its
    /// groups over.
    pub fn transport(self: &Arc<Self>, member: u8) -> TransportHold {
        let own = Arc::new(Mutex::new(None));
        let transport = AppTransport::over_port(
            AppLinkTable::new(),
            Stack {
                groups: Arc::clone(self),
                member,
                own: Arc::clone(&own),
            },
            None,
        );
        *own.lock() = Some(TransportHold::loose(&transport));
        transport
    }
}

/// One member's stack: it joins every group it is asked to, and hands what its session sends on a
/// group link to every other member of that group.
struct Stack {
    groups: Arc<Groups>,
    member: u8,
    /// The transport the stack is the port of, set once it is made.
    own: Arc<Mutex<Option<Loose<AppTransport>>>>,
}

impl Drop for Stack {
    fn drop(&mut self) {
        // The transport is going: no row names it after this.
        let own = *self.own.lock();
        self.groups.joined().retain(|j| Some(j.transport) != own);
    }
}

impl AppPort for Stack {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
        if kind != AppLinkKind::Group {
            return ProgramOpen::Refused;
        }
        let Some(transport) = *self.own.lock() else {
            return ProgramOpen::Refused;
        };
        self.groups.joined().push(Joined {
            member: self.member,
            group: group_of(locator),
            locator: locator.to_owned(),
            link,
            transport,
        });
        ProgramOpen::Up
    }

    fn send(&self, link: LinkHandle, bytes: &[u8]) -> ProgramSend {
        let others: Vec<(LinkHandle, TransportHold)> = {
            let joined = self.groups.joined();
            let Some(group) = joined
                .iter()
                .find(|j| j.member == self.member && j.link == link)
                .map(|j| j.group.clone())
            else {
                return ProgramSend::Closed;
            };
            joined
                .iter()
                .filter(|j| j.member != self.member && j.group == group)
                // SAFETY: a row names a transport whose storage stands (`Joined::transport`).
                .filter_map(|j| Some((j.link, unsafe { j.transport.hold() }?)))
                .collect()
        };
        if self.groups.silenced.lock().contains(&self.member) {
            return ProgramSend::Wrote(bytes.len());
        }
        let from = source(self.member);
        for (link, transport) in others {
            // A member that cannot take it now drops it, as a group socket does.
            let _ = transport.received(link, bytes, Some(from.as_str()));
        }
        ProgramSend::Wrote(bytes.len())
    }

    fn close(&self, link: LinkHandle) {
        self.groups
            .joined()
            .retain(|j| !(j.member == self.member && j.link == link));
    }
}
