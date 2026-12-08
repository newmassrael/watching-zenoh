//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-ext 1.10.2, file
// src/group.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial derivative
// and a modified one: upstream's items, their fields and their builders are here; the membership
// itself is the group the C ABIs join over the session's engine (`wz-ext-pubsub`'s
// `HostedGroup`, docs/design/zenoh-ext-on-the-session-engine.md, section 5), where upstream's runs
// four tasks of its own over the session's API.

//! To manage groups and group memberships

use std::{cmp::Ordering, convert::TryInto, fmt, sync::Arc, time::Duration};

use flume::Receiver;
use serde::{Deserialize, Serialize};
use wz_ext_pubsub::group::{GroupEventSink, HostedGroup, HostedGroupError};
use wz_session_core::{
    group_membership::{
        Member as EngineMember, MemberLiveliness as EngineLiveliness, DEFAULT_LEASE,
        VIEW_REFRESH_LEASE_RATIO,
    },
    group_view::GroupEvent as EngineEvent,
};
use zenoh::{
    internal::{
        advanced_host::{engine_priority, EngineHold, SessionHost},
        bail,
        runtime::ZRuntime,
        zerror,
    },
    key_expr::{keyexpr, OwnedKeyExpr},
    qos::Priority,
    Error as ZError, Result as ZResult, Session,
};

const DEFAULT_PRIORITY: Priority = Priority::DataHigh;

#[zenoh_macros::unstable]
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct JoinEvent {
    pub member: Member,
}

#[zenoh_macros::unstable]
#[derive(Serialize, Deserialize, Debug)]
pub struct LeaseExpiredEvent {
    pub mid: OwnedKeyExpr,
}

#[zenoh_macros::unstable]
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LeaveEvent {
    pub mid: OwnedKeyExpr,
}

#[zenoh_macros::unstable]
#[derive(Serialize, Deserialize, Debug)]
pub struct NewLeaderEvent {
    pub mid: OwnedKeyExpr,
}

/// Events exposed to the user to be informed for relevant changes in the group.
#[zenoh_macros::unstable]
#[derive(Serialize, Deserialize, Debug)]
pub enum GroupEvent {
    Join(JoinEvent),
    Leave(LeaveEvent),
    LeaseExpired(LeaseExpiredEvent),
    NewLeader(NewLeaderEvent),
}

impl GroupEvent {
    /// The event the engine's group told, or none for one that names an id no key expression
    /// is: a peer's record that the wire carried but this crate's types cannot hold.
    fn of_engine(event: &EngineEvent) -> Option<Self> {
        let mid = |mid: &str| OwnedKeyExpr::try_from(mid.to_owned()).ok();
        Some(match event {
            EngineEvent::Join(member) => GroupEvent::Join(JoinEvent {
                member: Member::of_engine(member)?,
            }),
            EngineEvent::Leave(left) => GroupEvent::Leave(LeaveEvent { mid: mid(left)? }),
            EngineEvent::LeaseExpired(expired) => {
                GroupEvent::LeaseExpired(LeaseExpiredEvent { mid: mid(expired)? })
            }
            EngineEvent::NewLeader(leader) => {
                GroupEvent::NewLeader(NewLeaderEvent { mid: mid(leader)? })
            }
        })
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[zenoh_macros::unstable]
pub enum MemberLiveliness {
    Auto,
    Manual,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[zenoh_macros::unstable]
pub struct Member {
    mid: OwnedKeyExpr,
    info: Option<String>,
    liveliness: MemberLiveliness,
    lease: Duration,
    refresh_ratio: f32,
    #[serde(skip)]
    priority: Priority,
}

impl Member {
    pub fn new<T>(mid: T) -> ZResult<Member>
    where
        T: TryInto<OwnedKeyExpr> + Send,
        <T as TryInto<OwnedKeyExpr>>::Error: Into<ZError>,
    {
        let mid: OwnedKeyExpr = mid.try_into().map_err(|e| e.into())?;
        if mid.is_wild() {
            bail!("Member ID is not allowed to contain wildcards: {}", mid);
        }
        Ok(Member {
            mid,
            info: None,
            liveliness: MemberLiveliness::Auto,
            lease: DEFAULT_LEASE,
            refresh_ratio: VIEW_REFRESH_LEASE_RATIO,
            priority: DEFAULT_PRIORITY,
        })
    }

    pub fn id(&self) -> &keyexpr {
        &self.mid
    }

    pub fn info<T>(mut self, i: T) -> Self
    where
        T: Into<String>,
    {
        self.info = Some(i.into());
        self
    }

    pub fn lease(mut self, d: Duration) -> Self {
        self.lease = d;
        self
    }

    pub fn liveliness(mut self, l: MemberLiveliness) -> Self {
        self.liveliness = l;
        self
    }

    pub fn refresh_ratio(mut self, r: f32) -> Self {
        self.refresh_ratio = r;
        self
    }

    pub fn priority(mut self, p: Priority) -> Self {
        self.priority = p;
        self
    }

    /// The record the group's wire carries of this member: everything but its priority, which
    /// upstream keeps out of the record too (`#[serde(skip)]`).
    fn engine_member(&self) -> EngineMember {
        EngineMember {
            mid: self.mid.to_string(),
            info: self.info.clone(),
            liveliness: match self.liveliness {
                MemberLiveliness::Auto => EngineLiveliness::Auto,
                MemberLiveliness::Manual => EngineLiveliness::Manual,
            },
            lease: self.lease,
            refresh_ratio: self.refresh_ratio,
        }
    }

    /// The member a record heard from the group stands for, with the priority upstream gives a
    /// member it reads, the default; none for an id no key expression is.
    fn of_engine(member: &EngineMember) -> Option<Member> {
        Some(Member {
            mid: OwnedKeyExpr::try_from(member.mid.clone()).ok()?,
            info: member.info.clone(),
            liveliness: match member.liveliness {
                EngineLiveliness::Auto => MemberLiveliness::Auto,
                EngineLiveliness::Manual => MemberLiveliness::Manual,
            },
            lease: member.lease,
            refresh_ratio: member.refresh_ratio,
            priority: Priority::default(),
        })
    }
}

#[zenoh_macros::unstable]
pub struct Group {
    hosted: HostedGroup<EngineHold>,
    gid: String,
    local_member: Member,
}

impl fmt::Debug for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Group")
            .field("gid", &self.gid)
            .field("local_member", &self.local_member)
            .finish()
    }
}

impl Drop for Group {
    /// Leave the group: the hosted group stops the member's beacon and its watchdog and retracts
    /// its subscriber and its queryable as it is dropped after this, where upstream's cancels the
    /// four tasks that hold them.
    fn drop(&mut self) {
        tracing::debug!("Leaving group {} as {}", self.gid, self.local_member.mid);
    }
}

impl Group {
    pub async fn join<T>(z: Arc<Session>, group: T, with: Member) -> ZResult<Group>
    where
        T: TryInto<OwnedKeyExpr>,
        <T as TryInto<OwnedKeyExpr>>::Error: Into<ZError>,
    {
        let group: OwnedKeyExpr = group.try_into().map_err(|e| e.into())?;
        if group.is_wild() {
            bail!("Group ID is not allowed to contain wildcards: {}", group);
        }
        let host = SessionHost::of(&z)?;
        let hosted = HostedGroup::join(
            host.engine().clone(),
            group.to_string(),
            with.engine_member(),
            engine_priority(with.priority),
        )
        .map_err(|refused| -> ZError {
            match refused {
                HostedGroupError::Id(id) => zerror!("Cannot join group {}: {:?}", group, id),
                HostedGroupError::Refused(why) => zerror!("Cannot join group {}: {}", group, why),
            }
            .into()
        })?;
        Ok(Group {
            hosted,
            gid: group.to_string(),
            local_member: with,
        })
    }

    /// Returns a receivers that will allow to receive notifications for group events.
    /// Notice that there can be a single subscription at the time, each call to subscribe
    /// will cancel the previous subscription.
    pub async fn subscribe(&self) -> Receiver<GroupEvent> {
        let (tx, rx) = flume::unbounded();
        // A receiver the program dropped ends nothing: its events go nowhere.
        let sink: GroupEventSink = Box::new(move |event: &EngineEvent| {
            if let Some(event) = GroupEvent::of_engine(event) {
                let _ = tx.send(event);
            }
        });
        // The group refuses a sink only from inside its own delivery, and the one delivery is a
        // send on a channel, which calls nothing of the program's. The sink it displaces is
        // dropped here, outside the group's locks.
        let _displaced = self.hosted.aggregate().subscribe(sink);
        rx
    }

    /// Returns the group identifier.
    pub fn group_id(&self) -> &str {
        &self.gid
    }

    /// Returns this member identifier.
    pub fn local_member_id(&self) -> &str {
        self.local_member.mid.as_str()
    }

    /// Returns the current group view, in other terms the list
    /// of group members.
    pub async fn view(&self) -> Vec<Member> {
        self.hosted
            .aggregate()
            .view()
            .iter()
            .filter_map(|member| {
                if member.mid == self.local_member.mid.as_str() {
                    Some(self.local_member.clone())
                } else {
                    Member::of_engine(member)
                }
            })
            .collect()
    }

    /// Wait for a view size to be established or times out. The resulting selector parameters
    /// indicates whether the desired view size has been established.
    pub async fn wait_for_view_size(&self, size: usize, timeout: Duration) -> bool {
        let group = Arc::clone(self.hosted.aggregate());
        // The group's wait holds its thread, as a C program's does: a thread of the blocking pool
        // takes it, so the caller's task does not hold a worker of its runtime.
        ZRuntime::Application
            .spawn_blocking(move || group.wait_for_view_size(size, timeout))
            .await
            .unwrap_or(false)
    }

    /// Returns the current group size.
    pub async fn size(&self) -> usize {
        self.hosted.aggregate().size()
    }

    /// Returns the evental leader for this group. Notice that a view change may cause
    /// a change on leader. Thus it is wise to always get the leader after a view change.
    pub async fn leader(&self) -> Member {
        let group = self.view().await;
        let mut leader = self.local_member.clone();
        for m in group {
            if leader.id().as_str().cmp(m.id().as_str()) == Ordering::Less {
                leader = m
            }
        }
        leader
    }
}
