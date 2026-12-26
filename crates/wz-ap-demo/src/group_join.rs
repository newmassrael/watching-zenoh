// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `--group-join` of the single-session run: join a zenoh-ext group as a member, hold the
//! membership and print each change of its view. One body and one text for either engine
//! (`sessions_driver::port`), so a leg that reads the lines gives the same verdict on the tokio run
//! (`tasks`) and on the cooperative one (`coop_demo`).

use crate::args::GroupJoinSpec;
#[cfg(feature = "group")]
use crate::sessions_driver::port::{DriverGroup, DriverSession, GroupNews};
#[cfg(feature = "group")]
use crate::sessions_driver::roles::group_member::GroupMemberAsk;

/// Join what `spec` asks on `session`, which reached its node, and hold the membership until the
/// caller drops this: leaving would retract what a peer's view is to show. A change of the view
/// that comes after the line of the join is printed, with the leader the view elects, which is
/// what a leg holds against a member of another implementation.
#[cfg(feature = "group")]
pub(crate) async fn group_join<S: DriverSession>(
    session: &S,
    spec: &GroupJoinSpec,
    say: impl Fn(log::Level, &str),
) {
    let GroupJoinSpec {
        group: name,
        member_id,
        lease_secs,
    } = spec;
    let member = GroupMemberAsk {
        id: member_id.clone(),
        lease: lease_secs.map(core::time::Duration::from_secs),
    };
    let mut group = match session.join_group(name, &member).await {
        Ok(group) => group,
        // Said, so a leg tells a member that never joined from one the peer never saw.
        Err(e) => {
            say(
                log::Level::Warn,
                &format!(
                    "wz-ap-demo: GROUP JOIN rejected group='{name}' member_id='{member_id}': {e}"
                ),
            );
            return;
        }
    };
    let size = group.members().await.len();
    say(
        log::Level::Info,
        &format!(
            "wz-ap-demo: JOINED GROUP group='{name}' member_id='{member_id}' \
             lease_secs={lease_secs:?} view_size={size}"
        ),
    );
    while let Some(GroupNews { kind, member }) = group.next().await {
        let members = group.members().await;
        let leader = group.leader().await;
        say(
            log::Level::Info,
            &format!(
                "wz-ap-demo: GROUP VIEW event={kind} mid='{member}' size={} leader='{leader}' \
                 members=[{}]",
                members.len(),
                members.join(","),
            ),
        );
    }
}

/// The line of a run that was asked to join and whose build has no group: a leg that waits for the
/// join must be able to tell the two apart.
#[cfg(not(feature = "group"))]
pub(crate) fn inert(spec: &GroupJoinSpec) -> String {
    format!(
        "wz-ap-demo: --group-join='{}' is INERT (built without the `group` feature); no group \
         will be joined. Also ignored: member_id='{}' lease_secs={:?}",
        spec.group, spec.member_id, spec.lease_secs,
    )
}

/// A line of the run in its log.
#[cfg(feature = "group")]
pub(crate) fn logged(level: log::Level, line: &str) {
    log::log!(level, "{line}");
}
