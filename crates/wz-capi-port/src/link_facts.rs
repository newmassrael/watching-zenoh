// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What an engine says of each of its links beside the row a connectivity reader is handed
//! ([`crate::SessionApi::face_link_facts_at`]): which end opened it, whether the two ends
//! have told each other what they held when it came up, and how many frames and messages it did
//! not carry; and what it counts of its links as a whole ([`SessionLinkCounts`]).
//! Neither upstream says any; a row is a value every face event copies, so these ride beside it,
//! read only when asked.

use wz_session_core::face::FaceLinkRow;

/// Which end opened a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LinkRole {
    /// The engine cannot say.
    Unstated = 0,
    /// This session dialled it.
    Dialled = 1,
    /// The peer dialled it, on a port the session listens on.
    Accepted = 2,
    /// A member of a multicast group the session joined.
    Group = 3,
}

/// What an engine says of one link beside its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkFacts {
    /// Which end opened it.
    pub role: LinkRole,
    /// Whether both ends told each other what they held when the link came up: the session's
    /// replay of its declarations over it sent its last turn, and the peer's own initial
    /// declarations ended with their Final. A declaration made after does not withdraw it.
    pub declarations_synced: bool,
    /// The frames the session handed the link that it did not write
    /// (`wz_session_core::transport_tx::LinkTx::lost_frames`), `None` where the engine keeps no
    /// count for the link: a group's member, whose frames the group's link sends, or an engine
    /// that keeps none.
    pub lost_frames: Option<u64>,
    /// The network messages the session accepted for the link and did not put on the wire in the
    /// link's current life, for any cause on its own side, a message sent in fragments counted
    /// once (`wz_session_core::transport_tx::LinkTx::messages_lost_this_life`): a group's member
    /// reports its group's link's. `None` where the engine keeps no such count.
    pub messages_lost_this_life: Option<u64>,
    /// The messages of [`Self::messages_lost_this_life`] over every life of the link's face,
    /// summed, saturating: a link the session dials again is the next life of the same face, so
    /// its count goes on from where the link before it left off, while an accepted link's face
    /// has its one life. `None` where the engine keeps no such count, and for a group's member,
    /// whose group's joins it does not follow.
    pub messages_lost_every_life: Option<u64>,
    /// The samples the dispatch lane of the link's path lost since the session opened: refused,
    /// taken out for a newer one, or left waiting when the session ended, every link of the path
    /// reporting its path's lane. `None` for a link whose path runs no dispatch task, and where
    /// the engine runs none.
    pub dispatch_lost: Option<u64>,
    /// The data messages the link lost in its current life after a frame had taken them
    /// (`wz_session_core::transport_tx::LinkTx::framed_data_lost_this_life`): what was dropped
    /// for want of room before that, and a control message, are none of them. `None` where the
    /// engine keeps no such count, and for a group's member, whose group's link is counted by
    /// [`SessionLinkCounts::groups_framed_data_lost_this_life`].
    #[cfg(feature = "link-loss-detail")]
    pub framed_data_lost_this_life: Option<u64>,
}

impl LinkFacts {
    /// What an engine that keeps neither fact says of `row`: a group's member is one by its row,
    /// any other link's role is unstated, and no link reads synced.
    pub fn unstated(row: &FaceLinkRow) -> Self {
        Self {
            role: if row.is_multicast {
                LinkRole::Group
            } else {
                LinkRole::Unstated
            },
            declarations_synced: false,
            lost_frames: None,
            messages_lost_this_life: None,
            messages_lost_every_life: None,
            dispatch_lost: None,
            #[cfg(feature = "link-loss-detail")]
            framed_data_lost_this_life: None,
        }
    }

    /// Whether a link's declarations read synced, the one rule every engine reads it by: the
    /// session has told the peer everything it holds (`ours`) and, where the two meet as the peer
    /// hat's two north-bound peers (`peer_hat`, `SessionLinkActions::meets_remote_as_peer_hat`),
    /// the peer ended its own initial declarations with their Final (`theirs`). Any other pair
    /// ends none, so the session's side alone says it; a peer whose role never arrived is no
    /// such pair.
    pub fn synced(ours: bool, peer_hat: Option<bool>, theirs: bool) -> bool {
        ours && (peer_hat != Some(true) || theirs)
    }
}

/// What an engine counts of its links as a whole, beside any one link's facts
/// ([`crate::SessionApi::session_link_counts`]): what no walk of the rows can sum, since a group's
/// link is reported by each of its members.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionLinkCounts {
    /// The unicast links of the session that went since it opened, each departure of a link that
    /// came up counted (a link that comes back and goes again counts again), saturating, whether
    /// or not a watcher of the links was set; no link's life resets it. `None` where the engine
    /// keeps no such count.
    pub links_lost: Option<u64>,
    /// Of those, the links whose peer the session had begun to tell its declarations before they
    /// went: its first send of them was made ready, or it had none to send and its telling ended.
    /// Saturating; `None` where the engine keeps no such count.
    #[cfg(feature = "link-loss-detail")]
    pub declared_links_lost: Option<u32>,
    /// The messages the links of the groups the session joined lost in their joins' current
    /// lives, each group's link once however many members it has, saturating; `None` where the
    /// engine keeps no such count.
    pub groups_messages_lost_this_life: Option<u64>,
    /// The samples the dispatch lanes of the session's paths lost since it opened, summed,
    /// saturating; `None` where the engine runs no dispatch task.
    pub dispatch_lost: Option<u64>,
    /// The data messages the links of the groups the session joined lost in their joins' current
    /// lives after a frame had taken them, each group's link once, saturating; `None` where the
    /// engine keeps no such count.
    #[cfg(feature = "link-loss-detail")]
    pub groups_framed_data_lost_this_life: Option<u64>,
}

/// What a session counted since its open ([`crate::SessionApi::session_counts`]), over every link
/// it held and every join of a group, those up and those let go of: no link's life resets a count,
/// and each saturates. The transport counters carry upstream's names and quantities
/// (`commons/zenoh-stats/src/stats.rs` @ `fn init_stats`), which upstream keeps for a
/// transport's life alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionCounts {
    /// The bytes written on the links, as they went on the wire.
    pub tx_bytes: u64,
    /// The bytes read off the links, as they came off the wire.
    pub rx_bytes: u64,
    /// The network messages sent.
    pub tx_n_msgs: u64,
    /// The network messages received.
    pub rx_n_msgs: u64,
    /// The messages the transport did not put on the wire: those dropped for want of room, and
    /// the writes a link refused.
    pub tx_n_dropped: u64,
    /// The messages received and dropped.
    pub rx_n_dropped: u64,
    /// The network messages the session accepted for a link and did not put on the wire, for any
    /// cause on its own side, summed over every life of every link and every join of a group.
    pub messages_lost: u64,
    /// The frames the session handed a link that the link did not write, over every link.
    pub frames_lost: u64,
    /// The unicast links of the session that came up and went (`SessionLinkCounts::links_lost`).
    pub links_lost: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_session_core::face::RowEnds;
    use wz_session_core::link::LinkCause;

    fn row(is_multicast: bool) -> FaceLinkRow {
        FaceLinkRow {
            zid: [7; 16],
            whatami: 1,
            is_qos: false,
            is_multicast,
            is_shm: false,
            link: 0,
            links: 1,
            ends: RowEnds::None,
            kind: None,
            mtu: 0,
            group: None,
            cause: LinkCause::UNSTATED,
            closed_whole: false,
            said: wz_session_core::face::SaidAt::NONE,
        }
    }

    #[test]
    fn an_engine_keeping_no_fact_names_a_member_by_its_row_and_no_link_synced_or_counted() {
        assert_eq!(
            LinkFacts::unstated(&row(true)),
            LinkFacts {
                role: LinkRole::Group,
                declarations_synced: false,
                lost_frames: None,
                messages_lost_this_life: None,
                messages_lost_every_life: None,
                dispatch_lost: None,
                #[cfg(feature = "link-loss-detail")]
                framed_data_lost_this_life: None,
            }
        );
        assert_eq!(
            LinkFacts::unstated(&row(false)),
            LinkFacts {
                role: LinkRole::Unstated,
                declarations_synced: false,
                lost_frames: None,
                messages_lost_this_life: None,
                messages_lost_every_life: None,
                dispatch_lost: None,
                #[cfg(feature = "link-loss-detail")]
                framed_data_lost_this_life: None,
            }
        );
    }

    /// The session's side is needed by every pair; the peer's Final only by two north-bound
    /// peers. Turned red by a rule that waits for a Final a router or a client never sends, or
    /// that reads two peers synced before the remote's Final.
    #[test]
    fn a_link_is_synced_by_both_sides_only_where_both_end_with_a_final() {
        for peer_hat in [None, Some(false), Some(true)] {
            for theirs in [false, true] {
                assert!(
                    !LinkFacts::synced(false, peer_hat, theirs),
                    "the session's side is owed: {peer_hat:?} {theirs}"
                );
            }
        }
        assert!(
            LinkFacts::synced(true, None, false),
            "no role, no Final owed"
        );
        assert!(LinkFacts::synced(true, Some(false), false), "not two peers");
        assert!(
            !LinkFacts::synced(true, Some(true), false),
            "two peers: the remote's Final is owed"
        );
        assert!(LinkFacts::synced(true, Some(true), true));
    }

    #[test]
    fn a_role_keeps_the_number_a_program_is_told() {
        assert_eq!(LinkRole::Unstated as u8, 0);
        assert_eq!(LinkRole::Dialled as u8, 1);
        assert_eq!(LinkRole::Accepted as u8, 2);
        assert_eq!(LinkRole::Group as u8, 3);
    }
}
