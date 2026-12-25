// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `group_view`: join the group `group` and print what the view of it shows.
//!
//! A zenoh group has no observer that is not a member: the view is built from
//! the announcements members make, and only a member hears them. This role
//! therefore joins as a member (`member_id` and `lease_ms` mean what they mean
//! for `group_member`) and reports, besides the join, every change of the view.
//!
//! With `size` it also judges the view once: it waits up to `timeout_ms` for the
//! view to hold at least that many members, the local one included, and says
//! whether it did, looking at the view as it joins, at each change and when the
//! time is up. The events keep being printed after the verdict.
//!
//! The event kinds are the variant names of the group module's own event type.
//! The group module declares `NewLeader` and never emits it, as upstream does:
//! the leader is a query over the view, not an event.
//!
//! Written over the session port, so both engines play it (`crate::sessions_driver::port`). It
//! needs the `group` build feature on either, as `--group-join` does.

#[cfg(feature = "group")]
use std::time::Duration;

#[cfg(feature = "group")]
use super::group_member::MemberAsk;
use crate::sessions_driver::port::both_engines;
#[cfg(feature = "group")]
use crate::sessions_driver::port::{DriverGroup, GroupNews};
use crate::sessions_driver::{Args, Ctx, DriverSession, KeyDef, KeyKind, RoleDef};

/// How long `size` is waited for when the document names no `timeout_ms`.
#[cfg(feature = "group")]
pub(crate) const DEFAULT_TIMEOUT_MS: u64 = 3_000;

// `timeout_ms` is optional and not `defaulted`: the rule below must tell a
// timeout the document wrote from one the table filled in, and a defaulted key
// reads the same either way.
pub(crate) static ROLE: RoleDef = RoleDef::gated(
    "group_view",
    &[
        KeyDef::required("group", KeyKind::Text),
        KeyDef::optional("member_id", KeyKind::Text),
        KeyDef::optional("lease_ms", KeyKind::Millis),
        KeyDef::optional("size", KeyKind::Count),
        KeyDef::optional("timeout_ms", KeyKind::Millis),
    ],
    "group",
    cfg!(feature = "group"),
    both_engines!(run),
)
.checked(check);

/// A timeout is the wait for `size`; without one it would be accepted and
/// silently mean nothing.
fn check(args: &Args) -> Vec<(&'static str, String)> {
    if args.int("timeout_ms").is_some() && args.int("size").is_none() {
        vec![(
            "timeout_ms",
            "is the wait for `size` and means nothing without it; name `size` or drop it"
                .to_string(),
        )]
    } else {
        Vec::new()
    }
}

/// The `view` line for the members of the view.
#[cfg(feature = "group")]
fn view_line(members: &[String]) -> String {
    format!("view size={} members={}", members.len(), members.join(","))
}

#[cfg(not(feature = "group"))]
async fn run<S: DriverSession>(_ctx: Ctx<S>) {}

#[cfg(feature = "group")]
async fn run<S: DriverSession>(ctx: Ctx<S>) {
    let name = ctx.text("group");
    let member = MemberAsk::of(ctx.args());
    let mut group = match ctx.session.join_group(&name, &member).await {
        Ok(group) => group,
        Err(e) => {
            ctx.say.line(&format!("refused group={name}: {e}"));
            return;
        }
    };
    ctx.say
        .line(&format!("joined group={name} member={}", member.id));

    // The size still to be judged.
    let mut wanted = ctx
        .int("size")
        .map(|n| usize::try_from(n).unwrap_or(usize::MAX));
    let time_is_up = tokio::time::sleep(Duration::from_millis(
        ctx.int("timeout_ms").unwrap_or(DEFAULT_TIMEOUT_MS),
    ));
    tokio::pin!(time_is_up);
    let mut members = group.members().await;
    loop {
        if let Some(size) = wanted.filter(|size| members.len() >= *size) {
            ctx.say.line(&format!("view reached size={size}"));
            wanted = None;
        }
        tokio::select! {
            news = group.next() => {
                let Some(GroupNews { kind, member }) = news else { break };
                ctx.say.line(&format!("event kind={kind} member={member}"));
                members = group.members().await;
                ctx.say.line(&view_line(&members));
            }
            () = &mut time_is_up, if wanted.is_some() => {
                members = group.members().await;
                if let Some(size) = wanted.filter(|size| members.len() < *size) {
                    ctx.say.line(&format!(
                        "view timed out size={size} have={}",
                        members.len()
                    ));
                    wanted = None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::{read_sessions_document, BuildCapabilities};
    use crate::sessions_driver::{DriverEntry, Value};

    fn doc(role: &str) -> String {
        format!(
            r#"{{ sessions: [ {{ name: "a", mode: "client", transport: "unicast",
            connect: {{ endpoints: ["tcp/127.0.0.1:7447"] }}, driver: [ {role} ] }} ] }}"#
        )
    }

    fn refused(role: &str) -> Vec<String> {
        match read_sessions_document(&doc(role)) {
            Ok(_) => Vec::new(),
            Err(refusals) => refusals.iter().map(|r| r.to_string()).collect(),
        }
    }

    fn entry(role: &str) -> DriverEntry {
        let plan = read_sessions_document(&doc(role)).expect("the document is accepted");
        plan.sessions[0].driver[0].clone()
    }

    #[test]
    fn the_role_is_available_exactly_when_the_feature_is() {
        assert_eq!(ROLE.available, cfg!(feature = "group"));
        assert_eq!(ROLE.feature, Some("group"));
        let this = BuildCapabilities::of_this_build();
        assert_eq!(this.driver_roles.contains(&"group_view"), ROLE.available);
    }

    /// Every key is read as written, and the timeout is not filled in when the
    /// document names none.
    #[test]
    fn the_accepted_document_is_read_into_its_keys() {
        assert_eq!(
            entry(
                r#"{ role: "group_view", group: "g", member_id: "v", lease_ms: 900, size: 2, timeout_ms: 5000, after_ms: 3 }"#
            ),
            DriverEntry {
                word: "group_view",
                after_ms: 3,
                args: Args::of(&[
                    ("group", Value::Text("g".into())),
                    ("member_id", Value::Text("v".into())),
                    ("lease_ms", Value::Int(900)),
                    ("size", Value::Int(2)),
                    ("timeout_ms", Value::Int(5000)),
                ]),
            }
        );
        assert_eq!(
            entry(r#"{ role: "group_view", group: "g", size: 3 }"#).args,
            Args::of(&[("group", Value::Text("g".into())), ("size", Value::Int(3)),])
        );
        assert_eq!(
            entry(r#"{ role: "group_view", group: "g" }"#).args,
            Args::of(&[("group", Value::Text("g".into()))])
        );
    }

    #[test]
    fn a_key_missing_misplaced_or_of_the_wrong_kind_is_refused_by_path() {
        assert_eq!(
            refused(r#"{ role: "group_view", size: 2 }"#),
            vec!["sessions[0].driver[0].group: required, a string"]
        );
        assert_eq!(
            refused(r#"{ role: "group_view", group: "g", payload: "x" }"#),
            vec!["sessions[0].driver[0].payload: not a key of the `group_view` role"]
        );
        assert_eq!(
            refused(r#"{ role: "group_view", group: "g", size: 0 }"#),
            vec!["sessions[0].driver[0].size: must be a positive integer"]
        );
        assert_eq!(
            refused(r#"{ role: "group_view", group: "g", size: 2, timeout_ms: "soon" }"#),
            vec!["sessions[0].driver[0].timeout_ms: must be a positive integer"]
        );
    }

    /// The cross-key rule: a timeout without the size it waits for is refused at
    /// the timeout, and with the size it is accepted.
    #[test]
    fn a_timeout_without_a_size_is_refused_naming_the_key() {
        assert_eq!(
            refused(r#"{ role: "group_view", group: "g", timeout_ms: 500 }"#),
            vec![
                "sessions[0].driver[0].timeout_ms: is the wait for `size` and means nothing \
                 without it; name `size` or drop it"
            ]
        );
        assert!(
            refused(r#"{ role: "group_view", group: "g", size: 2, timeout_ms: 500 }"#).is_empty()
        );
        assert!(refused(r#"{ role: "group_view", group: "g", size: 2 }"#).is_empty());
    }

    /// A build that was made without the feature refuses the role by key path,
    /// naming the feature to build with.
    #[test]
    fn a_build_without_the_feature_refuses_the_role_by_key_path() {
        let plan = read_sessions_document(&doc(r#"{ role: "group_view", group: "g" }"#))
            .expect("the document is accepted");
        let without = BuildCapabilities {
            multicast: false,
            iface: false,
            scouting_responder: false,
            access_multicast: false,
            driver_roles: Vec::new(),
            schemes: vec!["tcp"],
            coop_engine: false,
        };
        let refusals: Vec<String> = plan
            .build_refusals(&without)
            .iter()
            .map(|r| r.to_string())
            .collect();
        assert_eq!(
            refusals,
            vec![
                "sessions[0].driver[0].role: the `group_view` role needs the `group` build \
                 feature (build: cargo build -p wz-ap-demo --features group)"
            ]
        );
    }

    #[cfg(feature = "group")]
    #[test]
    fn the_view_line_lists_the_members_sorted_and_counts_them() {
        use crate::sessions_driver::port::sorted;
        let view = |ids: &[&str]| view_line(&sorted(ids.iter().map(|id| (*id).to_owned())));
        assert_eq!(view(&["m2", "m10", "a"]), "view size=3 members=a,m10,m2");
        assert_eq!(view(&["only"]), "view size=1 members=only");
    }
}
