// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An in-memory network of multicast groups that the program's stacks of several sessions share,
//! for the tests of both engines (`test-groups`, a feature their test builds alone turn on). A
//! group link a member's stack opens is the group its locator names; a datagram sent on it is
//! handed to every other member joined to the same group, from that member's address, and to no
//! member of another group, as a host that reports where a datagram was sent hands it in.

use alloc::borrow::ToOwned;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use std::sync::{Mutex, MutexGuard, PoisonError};

use wz_session_core::app_link_table::{
    AppLinkKind, AppLinkTable, LinkHandle, ProgramOpen, ProgramSend,
};
use wz_session_core::app_transport::{AppPort, AppTransport, LockedCall, TableLock};

/// One group link a member's stack opened.
struct Joined {
    member: u8,
    group: String,
    locator: String,
    link: LinkHandle,
    transport: Weak<AppTransport>,
}

/// The groups the members' stacks share.
#[derive(Default)]
pub struct Groups {
    joined: Mutex<Vec<Joined>>,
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
        self.joined.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The locators `member`'s stack was asked to join and holds now, in the order it was asked.
    pub fn opened_by(&self, member: u8) -> Vec<String> {
        self.joined()
            .iter()
            .filter(|joined| joined.member == member)
            .map(|joined| joined.locator.clone())
            .collect()
    }

    /// The transport of `member`'s stack on these groups: one the engine of a session opens its
    /// groups over.
    pub fn transport(self: &Arc<Self>, member: u8) -> Arc<AppTransport> {
        let own = Arc::new(Mutex::new(Weak::new()));
        let transport = Arc::new(AppTransport::new(
            Box::new(Table(Mutex::new(AppLinkTable::new()))),
            Box::new(Stack {
                groups: Arc::clone(self),
                member,
                own: Arc::clone(&own),
            }),
        ));
        *own.lock().unwrap_or_else(PoisonError::into_inner) = Arc::downgrade(&transport);
        transport
    }
}

/// One member's stack: it joins every group it is asked to, and hands what its session sends on a
/// group link to every other member of that group.
struct Stack {
    groups: Arc<Groups>,
    member: u8,
    own: Arc<Mutex<Weak<AppTransport>>>,
}

impl AppPort for Stack {
    fn open(&self, link: LinkHandle, kind: AppLinkKind, locator: &str) -> ProgramOpen {
        if kind != AppLinkKind::Group {
            return ProgramOpen::Refused;
        }
        let transport = self
            .own
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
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
        let others: Vec<(LinkHandle, Arc<AppTransport>)> = {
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
                .filter_map(|j| Some((j.link, j.transport.upgrade()?)))
                .collect()
        };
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

/// A member's table of links, under a lock of its own.
struct Table(Mutex<AppLinkTable>);

impl TableLock for Table {
    fn lock_with(&self, f: &mut dyn FnMut(&mut AppLinkTable) -> LockedCall) -> LockedCall {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}
