// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A message READ and WRITTEN by its layout: one table of places, taken one way for a payload that
//! arrived and the other way for one to send, with no allocation.
//!
//! The table is data ([`Layout`]), read once from a document or linked as a constant. Reading and
//! writing by the same table is what keeps a node that sends a message and a tool that reads it
//! from meaning different bytes by one name: what [`write`](fn@write) wrote, [`read`] reads back,
//! and a record's header read is written back as it was.

pub use wz_app_schema::layout_table::*;
#[cfg(feature = "alloc")]
pub use wz_app_schema::message_layout::MessageLayout;
