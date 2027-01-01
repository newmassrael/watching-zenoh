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
    pub frames_lost_this_life: Option<u64>,
    /// The network messages sent for the link that the session did not put on the wire in the
    /// link's current life, for any cause on its own side and whatever their senders were told, a
    /// message sent in fragments counted once
    /// (`wz_session_core::transport_tx::LinkTx::messages_lost_this_life`): a group's member reports
    /// its group's link's. `None` where the engine keeps no such count.
    pub messages_lost_this_life: Option<u64>,
    /// The messages of [`Self::messages_lost_this_life`] over every life of the link's face,
    /// summed, saturating: a link the session dials again is the next life of the same face, so
    /// its count goes on from where the link before it left off, while an accepted link's face
    /// has its one life. `None` where the engine keeps no such count, and for a group's member,
    /// whose group's joins it does not follow.
    pub messages_lost_every_life: Option<u64>,
    /// The samples the dispatch lane of the link's path lost since the session opened: refused,
    /// taken out for a newer one, or left waiting when the session ended, every link of the path
    /// reporting its path's lane. 0 for a link whose path runs no dispatch task, and where the
    /// engine runs none: with no lane there is none to lose one.
    pub dispatch_dropped: u64,
    /// The data messages the link lost in its current life after a frame had taken them
    /// (`wz_session_core::transport_tx::LinkTx::framed_data_lost_this_life`): what was dropped
    /// for want of room before that, and a control message, are none of them. `None` where the
    /// engine keeps no such count, and for a group's member, whose group's link is counted by
    /// [`SessionLinkCounts::framed_data_lost_this_life`].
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
            frames_lost_this_life: None,
            messages_lost_this_life: None,
            messages_lost_every_life: None,
            dispatch_dropped: 0,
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

/// What an engine counts of its links as a whole ([`crate::SessionApi::session_link_counts`]): its
/// unicast links that are up, by the end that opened each and by whether its declarations are
/// synced, with what they and the links of the groups it joined lost in their current lives. A
/// group's members, and a link whose role the engine cannot say, are counted in none.
///
/// The counts are the body of the struct an ABI writes for its program (`zext_session_links_t`,
/// after its size), laid out as that struct's header lays them out, so what the engine counted is
/// what the program reads and no field is copied into another's: the fields keep their order.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionLinkCounts {
    /// The links up that the session dialled.
    pub dialled: usize,
    /// The links up that it accepted.
    pub accepted: usize,
    /// Of [`Self::dialled`], those whose declarations are synced.
    pub dialled_synced: usize,
    /// Of [`Self::accepted`], those whose declarations are synced.
    pub accepted_synced: usize,
    /// The frames the counted links did not write, summed, saturating. A link whose count the
    /// engine does not keep adds none.
    pub frames_lost_this_life: u64,
    /// The messages the counted links lost in their current lives, and those the links of the
    /// groups the session joined lost in their joins', each group's link once however many members
    /// it has, summed, saturating. A link whose count the engine does not keep adds none.
    pub messages_lost_this_life: u64,
    /// The data messages those links and groups lost after a frame had taken them, summed as
    /// [`Self::messages_lost_this_life`] is; [`Self::UNREAD`] in a build without
    /// `link-loss-detail`.
    pub framed_data_lost_this_life: u64,
}

impl Default for SessionLinkCounts {
    /// No link counted, and what the build keeps no count of said so.
    fn default() -> Self {
        Self {
            dialled: 0,
            accepted: 0,
            dialled_synced: 0,
            accepted_synced: 0,
            frames_lost_this_life: 0,
            messages_lost_this_life: 0,
            framed_data_lost_this_life: if cfg!(feature = "link-loss-detail") {
                0
            } else {
                Self::UNREAD
            },
        }
    }
}

impl SessionLinkCounts {
    /// A count the engine does not keep.
    pub const UNREAD: u64 = u64::MAX;

    /// Count `links` links that `facts` is said of, whose losses in `facts` are all of theirs
    /// summed.
    // Each count is added to on every link, by none where the link is not of its end: a count chosen
    // by a branch makes the four an array the walk keeps in memory, and its sums cannot stay in
    // registers. The links of a session are values it holds, so no count of them wraps.
    #[inline]
    pub fn count(&mut self, facts: &LinkFacts, links: usize) {
        let of = |counted: bool| if counted { links } else { 0 };
        let dialled = facts.role == LinkRole::Dialled;
        let accepted = facts.role == LinkRole::Accepted;
        if !(dialled | accepted) {
            return;
        }
        let synced = facts.declarations_synced;
        self.dialled = self.dialled.wrapping_add(of(dialled));
        self.accepted = self.accepted.wrapping_add(of(accepted));
        self.dialled_synced = self.dialled_synced.wrapping_add(of(dialled & synced));
        self.accepted_synced = self.accepted_synced.wrapping_add(of(accepted & synced));
        self.frames_lost_this_life = self
            .frames_lost_this_life
            .saturating_add(facts.frames_lost_this_life.unwrap_or(0));
        self.add_messages_lost(facts.messages_lost_this_life.unwrap_or(0));
        #[cfg(feature = "link-loss-detail")]
        {
            let framed = facts.framed_data_lost_this_life.unwrap_or(0);
            self.framed_data_lost_this_life =
                self.framed_data_lost_this_life.saturating_add(framed);
        }
    }

    /// Add `messages` a counted link lost in its current life, or a joined group's link in its
    /// join's.
    pub fn add_messages_lost(&mut self, messages: u64) {
        self.messages_lost_this_life = self.messages_lost_this_life.saturating_add(messages);
    }
}

/// What a session counted since its open ([`crate::SessionApi::session_counts`]), over every link
/// it held and every join of a group, those up and those let go of: no link's life resets a count,
/// and each saturates. In a name, `lost` is what was not sent, `dropped` what was received and let
/// go of, `missed` what never arrived and `refused` what was turned away. The transport counters
/// carry upstream's names and quantities (`commons/zenoh-stats/src/stats.rs` @ `fn init_stats`),
/// which upstream keeps for a transport's life alone. A count the engine does not keep reads
/// [`Self::UNREAD`], never as none: the first four are kept by a build with `transport-stats`
/// alone. The body of the struct an ABI writes (`zext_session_counts_t`), as
/// [`SessionLinkCounts`] is of its own: the fields keep their order.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionCounts {
    /// The bytes written on the links, as they went on the wire.
    pub tx_bytes: u64,
    /// The bytes read off the links, as they came off the wire.
    pub rx_bytes: u64,
    /// The network messages sent.
    pub tx_n_msgs: u64,
    /// The network messages received.
    pub rx_n_msgs: u64,
    /// The unicast links of the session that went since it opened, each departure of a link that
    /// came up counted (a link that comes back and goes again counts again), whether or not a
    /// watcher of the links was set.
    pub links_lost: u64,
    /// Of [`Self::links_lost`], the links whose peer the session had begun to tell its
    /// declarations before they went: its first send of them was made ready, or it had none to
    /// send and its telling ended. Kept by a build with `link-loss-detail`.
    pub declared_links_lost: u64,
    /// The network messages sent for a link that the session did not put on the wire, for any
    /// cause on its own side, summed over every life of every link and every join of a group.
    pub messages_lost: u64,
    /// The frames the session handed a link that the link did not write, over every link.
    pub frames_lost: u64,
    /// The messages the session received whole or in part and let go of, each once, whatever the
    /// cause but for those of the two counts after this one, which hold nothing in common with it:
    /// for a limit of its own (a key, a value or a query longer than it reads, a message in more
    /// fragments than it holds, rows that were full), or for what it could not read.
    pub messages_dropped: u64,
    /// The samples received that the dispatch lanes of the session's paths let go of, summed; none
    /// where the engine runs no dispatch task. Each link of a path reports its path's lane
    /// ([`LinkFacts::dispatch_dropped`]), so no sum over the links is this.
    pub dispatch_dropped: u64,
    /// The messages the session let go of for naming their key by a number it could not read: one of
    /// a group's member that says another list of keys, or one its sender is not known to have
    /// declared nor the session's list to hold. Of a link's peer and of a group's member alike.
    pub unread_key_dropped: u64,
    /// The frames of the session's peers and of its groups' members that did not arrive before a
    /// later one did: the numbers a `Frame` or a `Fragment` takes, one each, that the next one, or a
    /// member's JOIN, went past, but for those their sender says it left out. A member let go of as its
    /// lease ran out is counted so by the JOIN it is back by, less its frames that arrived meanwhile
    /// ([`Self::frames_refused`]).
    pub frames_missed: u64,
    /// The `Frame`s and `Fragment`s received of a group's nodes while they are no members: before the
    /// first JOIN heard of one, while the table has no room for it, and once it was let go of. None of
    /// their samples, queries and replies is read.
    pub frames_refused: u64,
    /// The samples the caches of the session's publishers kept and let go of for want of room, below
    /// their depth, so a subscriber that asks later does not hear them. Of what the session sent, so
    /// nothing in common with [`Self::messages_dropped`]. Written by the ABI whose places hold the
    /// caches ([`AbiPlaces::write_counts`](crate::AbiPlaces::write_counts)), as the one after it.
    pub history_dropped: u64,
    /// The samples those publishers put that no cache had room to keep at all.
    pub history_not_kept: u64,
    /// The bytes the streams of the links that ended took and their peers' hosts had not acknowledged
    /// then, summed over the links. Whether they arrived nothing tells, so none of them is in
    /// [`Self::messages_lost`]. [`Self::UNREAD`] once a link ended over a stack that counts none.
    pub bytes_unacknowledged: u64,
}

impl SessionCounts {
    /// A count the engine does not keep.
    pub const UNREAD: u64 = SessionLinkCounts::UNREAD;

    /// No count kept: what an engine starts from, which writes each one it keeps.
    pub const NONE_KEPT: Self = Self {
        tx_bytes: Self::UNREAD,
        rx_bytes: Self::UNREAD,
        tx_n_msgs: Self::UNREAD,
        rx_n_msgs: Self::UNREAD,
        links_lost: Self::UNREAD,
        declared_links_lost: Self::UNREAD,
        messages_lost: Self::UNREAD,
        frames_lost: Self::UNREAD,
        messages_dropped: Self::UNREAD,
        dispatch_dropped: Self::UNREAD,
        unread_key_dropped: Self::UNREAD,
        frames_missed: Self::UNREAD,
        frames_refused: Self::UNREAD,
        history_dropped: Self::UNREAD,
        history_not_kept: Self::UNREAD,
        bytes_unacknowledged: Self::UNREAD,
    };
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
                frames_lost_this_life: None,
                messages_lost_this_life: None,
                messages_lost_every_life: None,
                dispatch_dropped: 0,
                #[cfg(feature = "link-loss-detail")]
                framed_data_lost_this_life: None,
            }
        );
        assert_eq!(
            LinkFacts::unstated(&row(false)),
            LinkFacts {
                role: LinkRole::Unstated,
                declarations_synced: false,
                frames_lost_this_life: None,
                messages_lost_this_life: None,
                messages_lost_every_life: None,
                dispatch_dropped: 0,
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

    /// What a link of `role` says that lost one frame, two messages and three framed data messages.
    fn lossy(role: LinkRole, declarations_synced: bool) -> LinkFacts {
        LinkFacts {
            role,
            declarations_synced,
            frames_lost_this_life: Some(1),
            messages_lost_this_life: Some(2),
            messages_lost_every_life: Some(64),
            dispatch_dropped: 64,
            #[cfg(feature = "link-loss-detail")]
            framed_data_lost_this_life: Some(3),
        }
    }

    /// Each unicast link is counted by its role, and among the synced of that role when it is, and
    /// what it lost summed; a group's member and a link of no stated role are counted in none,
    /// their losses included, and a count a link does not keep adds none. No link's dispatch lane
    /// is summed: each link of a path reports its path's. Turned red by a count that takes a
    /// member for a dialled link, a synced count that ignores the role, one count written in
    /// another's place, or a sum over the links counted in none.
    #[test]
    fn the_links_are_counted_by_role_and_by_sync_with_what_they_lost() {
        let mut counts = SessionLinkCounts::default();
        for (role, synced) in [
            (LinkRole::Dialled, true),
            (LinkRole::Dialled, false),
            (LinkRole::Accepted, false),
            (LinkRole::Accepted, false),
            (LinkRole::Accepted, true),
            (LinkRole::Group, true),
            (LinkRole::Unstated, true),
        ] {
            counts.count(&lossy(role, synced), 1);
        }
        counts.count(
            &LinkFacts {
                role: LinkRole::Accepted,
                ..LinkFacts::unstated(&row(false))
            },
            1,
        );
        assert_eq!(
            counts,
            SessionLinkCounts {
                dialled: 2,
                accepted: 4,
                dialled_synced: 1,
                accepted_synced: 1,
                frames_lost_this_life: 5,
                messages_lost_this_life: 10,
                framed_data_lost_this_life: if cfg!(feature = "link-loss-detail") {
                    15
                } else {
                    SessionLinkCounts::UNREAD
                },
            }
        );
    }

    /// A face of several links says its facts once for all of them: each is counted, each synced
    /// where the face is, and their losses, summed in the facts, once. Turned red by losses added
    /// a link, or by a synced count of one a face.
    #[test]
    fn the_links_of_one_face_are_each_counted_and_their_losses_once() {
        let mut counts = SessionLinkCounts::default();
        counts.count(&lossy(LinkRole::Accepted, true), 2);
        assert_eq!((counts.accepted, counts.accepted_synced), (2, 2));
        assert_eq!(counts.frames_lost_this_life, 1);
        assert_eq!(counts.messages_lost_this_life, 2);
        #[cfg(feature = "link-loss-detail")]
        assert_eq!(counts.framed_data_lost_this_life, 3);
    }

    /// What a group's link lost is added to the counted links', and each sum stays at its ceiling
    /// rather than wrapping to a small count. Turned red by a wrapping sum.
    #[test]
    fn a_groups_losses_are_added_and_each_sum_stays_at_its_ceiling() {
        let mut counts = SessionLinkCounts::default();
        counts.count(&lossy(LinkRole::Dialled, false), 1);
        counts.add_messages_lost(9);
        assert_eq!(counts.messages_lost_this_life, 11);
        counts.add_messages_lost(u64::MAX - 1);
        assert_eq!(counts.messages_lost_this_life, u64::MAX);
        let most = LinkFacts {
            frames_lost_this_life: Some(u64::MAX),
            #[cfg(feature = "link-loss-detail")]
            framed_data_lost_this_life: Some(u64::MAX),
            ..lossy(LinkRole::Dialled, false)
        };
        counts.count(&most, 1);
        assert_eq!(counts.frames_lost_this_life, u64::MAX);
        #[cfg(feature = "link-loss-detail")]
        assert_eq!(counts.framed_data_lost_this_life, u64::MAX);
    }

    #[test]
    fn a_role_keeps_the_number_a_program_is_told() {
        assert_eq!(LinkRole::Unstated as u8, 0);
        assert_eq!(LinkRole::Dialled as u8, 1);
        assert_eq!(LinkRole::Accepted as u8, 2);
        assert_eq!(LinkRole::Group as u8, 3);
    }
}
