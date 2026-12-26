// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What tells one publication from every other of its key: the parts its sender or a router wrote on it
//! that stand from there on.

use crate::source_info::SourceRef;

/// What tells one publication from every other of its key: at least one of the two parts. A
/// publication that carries neither has no name, and two copies of one read as two publications.
#[derive(Clone, Copy, Debug)]
pub struct MessageName<'a> {
    /// The timestamp it carries, its time and its clock's id, which a clock gives to one message: the
    /// publisher wrote it, or the first router it came to that stamps, so one copy may lack what
    /// another has.
    pub stamp: Option<(u64, &'a [u8])>,
    /// The number its publisher gave it, with its payload: a publisher numbers its messages as it
    /// likes, and one that gives a number twice sends two.
    pub source: Option<(SourceRef<'a>, &'a [u8])>,
}

impl<'a> MessageName<'a> {
    /// The name of a publication that carries `stamp`, its time and its clock's id, `source` and
    /// `payload`, `None` for a payload that lies in more runs than one.
    pub fn of(
        stamp: Option<(u64, &'a [u8])>,
        source: Option<SourceRef<'a>>,
        payload: Option<&'a [u8]>,
    ) -> Option<Self> {
        let source = source.zip(payload);
        (stamp.is_some() || source.is_some()).then_some(Self { stamp, source })
    }
}
