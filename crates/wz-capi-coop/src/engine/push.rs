// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Push: everything of the engine that writes or reads one.

use super::*;
use wz_capi_port::{FilteredPut, FilteredWrite};
use wz_session_core::face_send::{self, after_probe, AfterProbe, FaceSend, ProbeAnswer};
use wz_session_core::filter_verdicts::{PutBrings, PutWay};
use wz_session_core::lent_push;
use wz_session_core::link_restriction::RowLinks;
use wz_session_core::metadata::PushMetadata;
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::publish_options::{PlainPutParams, PublishError, PublishOptions};
use wz_session_core::push_build;
use wz_session_core::sample::{QosLevel, SampleKind};
use wz_session_core::session_actions::EgressAsk;
use wz_session_core::session_actions::{Probed, PushAsk};

// A take of the session made to decide a put, and the decision.
pub(in crate::engine) mod deciding;
// The put pipeline, from a publish's entry to each link's leg.
pub(in crate::engine) mod put;
// A publish to all of its faces or none (`atomic-tx`, and a publish to a set of nodes).
#[cfg(wz_promises)]
pub(in crate::engine) mod atomic;
// The Pushes a session reads, and its own puts, handed to its subscribers.
pub(in crate::engine) mod receive;
// What a publish states beyond its key and payload, and what of it the engine refuses.
pub(in crate::engine) mod statements;
// The subscribers' rows a read team hands a Push to with nothing of the session held.
#[cfg(wz_pushes_apart)]
pub(in crate::engine) mod published;
// The Pushes of one publisher on one link a read knows by their bytes and hands as a run, and the
// count of the subscribers' rows a run stands on.
#[cfg(wz_push_runs)]
pub(in crate::engine) mod repeats;
#[cfg(all(wz_push_runs, not(wz_pushes_apart)))]
pub(in crate::engine) mod rows_moved;

pub(in crate::engine) use deciding::Fresh;
pub(in crate::engine) use put::*;
