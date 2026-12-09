// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A change of the session's declarations copied out of the tables that lend its texts into a
//! holder of a fixed room of text, and read back off it: a plan's (`wz_plans`), written to each
//! face after the session's lock, and the session's keep of the changes an operation decided under
//! its take (`wz_send_lock`), written once the take is let go of. The copy and the read are the
//! change's one walk over its text fields (`Change::in_form`), so a change is held in no shape of
//! a holder's own.

use wz_session_control::{Change, Texts};
use wz_session_core::named_key::{KeyShape, NamedKey};

use super::replay::Delta;

/// Where a text copied into a holder lies in its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) at: u32,
    pub(super) len: u32,
}

impl Span {
    /// The last `len` bytes of this text: a rest of a key after a declaration, read where the
    /// key was copied rather than copied again.
    pub(super) fn tail(self, len: usize) -> Option<Self> {
        let len = u32::try_from(len).ok()?;
        Some(Self {
            at: self.at.checked_add(self.len.checked_sub(len)?)?,
            len,
        })
    }
}

/// A change as a holder keeps it ([`Change`]): its texts copied into the holder's text, an
/// entity's key with the shape the tables named it by, so the copy is named on the wire as the
/// tables named the key.
pub(super) type Kept = Change<Span, (Span, KeyShape)>;

/// A holder of copied texts, of a fixed room.
pub(super) trait Copies {
    /// Copy `text` in: where it lies, or `None` with nothing copied where no room is left for it.
    fn copy(&mut self, text: &str) -> Option<Span>;

    /// The text copied at `span`.
    fn text(&self, span: Span) -> &str;
}

/// `delta` as `holder` keeps it, its texts copied in: `None` for a declaration whose key the
/// tables name no more, or where the holder has no room for its texts.
pub(super) fn kept_of<H: Copies + ?Sized>(holder: &mut H, delta: &Delta<'_>) -> Option<Kept> {
    delta.in_form(&mut Copying(holder))
}

/// The change `kept` tells, read off `holder`, which copied it: [`Change::Unnamed`] for a key
/// its copy names no more.
pub(super) fn delta_of<'h, H: Copies + ?Sized>(holder: &'h H, kept: &Kept) -> Delta<'h> {
    kept.in_form(&mut Reading(holder))
        .unwrap_or(Change::Unnamed)
}

/// A change's texts copied into a holder: `None` where the holder has no room for one.
struct Copying<'h, H: ?Sized>(&'h mut H);

impl<'t, H: Copies + ?Sized> Texts<&'t str, NamedKey<'t>> for Copying<'_, H> {
    type Out = Span;
    type OutKey = (Span, KeyShape);

    fn text(&mut self, text: &'t str) -> Option<Span> {
        self.0.copy(text)
    }

    fn rest(&mut self, kept: Span, whole: &'t str, rest: &'t str) -> Option<Span> {
        if whole.ends_with(rest) {
            kept.tail(rest.len())
        } else {
            self.0.copy(rest)
        }
    }

    fn key(&mut self, key: NamedKey<'t>) -> Option<(Span, KeyShape)> {
        Some((self.0.copy(key.text())?, key.shape()))
    }
}

/// A change's texts read back off the holder that copied them.
struct Reading<'h, H: ?Sized>(&'h H);

impl<'h, H: Copies + ?Sized> Texts<Span, (Span, KeyShape)> for Reading<'h, H> {
    type Out = &'h str;
    type OutKey = NamedKey<'h>;

    fn text(&mut self, text: Span) -> Option<&'h str> {
        let holder = self.0;
        Some(holder.text(text))
    }

    fn rest(&mut self, _: &'h str, _: Span, rest: Span) -> Option<&'h str> {
        let holder = self.0;
        Some(holder.text(rest))
    }

    /// `None` for a copy the key's shape names no key by.
    fn key(&mut self, (key, shape): (Span, KeyShape)) -> Option<NamedKey<'h>> {
        let holder = self.0;
        shape.name(holder.text(key))
    }
}
