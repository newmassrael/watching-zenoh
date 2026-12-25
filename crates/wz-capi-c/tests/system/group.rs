// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Members of a zenoh-ext group on this library's sessions, joined through its doors.

use std::ffi::c_void;

use wz_capi_c::abi::{z_owned_session_t, z_view_string_t};
use wz_capi_c::group::{
    wz_capi_c_closure_member, wz_capi_c_group_drop, wz_capi_c_group_join, wz_capi_c_group_loan,
    wz_capi_c_group_view, wz_capi_c_loaned_member_t, wz_capi_c_member_id,
    wz_capi_c_member_lease_ms, wz_capi_c_member_new, wz_capi_c_member_options_default,
    wz_capi_c_member_options_t, wz_capi_c_moved_closure_member_t, wz_capi_c_moved_group_t,
    wz_capi_c_moved_member_t, wz_capi_c_owned_closure_member_t, wz_capi_c_owned_group_t,
    wz_capi_c_owned_member_t,
};
use wz_capi_c::result::Z_OK;
use wz_capi_c::session::z_session_loan;
use wz_capi_c::string::{z_string_data, z_string_len, z_view_string_loan};

use crate::node::Key;

/// The lease every member of this library states: no wait of a test outlives it, so none leaves a
/// view by it.
pub(crate) const HOUR_MS: u64 = 3_600_000;

/// How soon a member's keep-alive follows its join.
#[derive(Clone, Copy)]
pub(crate) enum Beacon {
    /// Every half second.
    Often,
    /// Three quarters of the lease in: past every wait of a test, so the member's announcement is
    /// all that tells of it.
    // The files that join a silent member are those of the zenoh-ext oracle.
    #[allow(dead_code)]
    Never,
}

/// A group a session joined, left when this is dropped.
pub(crate) struct Joined(wz_capi_c_owned_group_t);

impl Joined {
    /// `session` as the member `id` of `group`.
    pub(crate) fn by(session: &z_owned_session_t, group: &str, id: &str, beacon: Beacon) -> Self {
        let (group, id) = (Key::of(group), Key::of(id));
        // SAFETY: the options, the member and the group are locals the doors write and are handed on
        // by move; the session and the keys stand for the calls.
        unsafe {
            let mut options: wz_capi_c_member_options_t = std::mem::zeroed();
            wz_capi_c_member_options_default(&mut options);
            options.lease_ms = HOUR_MS;
            options.refresh_ratio = match beacon {
                Beacon::Often => 500.0 / HOUR_MS as f32,
                Beacon::Never => 0.75,
            };
            let mut member: wz_capi_c_owned_member_t = std::mem::zeroed();
            let made = wz_capi_c_member_new(&mut member, id.loan(), &mut options);
            assert_eq!(made, Z_OK);
            let member = (&raw mut member).cast::<wz_capi_c_moved_member_t>();
            let mut joined: wz_capi_c_owned_group_t = std::mem::zeroed();
            let session = z_session_loan(session);
            let answered = wz_capi_c_group_join(&mut joined, session, group.loan(), member);
            assert_eq!(answered, Z_OK);
            Self(joined)
        }
    }

    /// The members in its view, itself among them, by id and with the lease each stated.
    pub(crate) fn view(&self) -> Vec<(String, u64)> {
        let mut members: Vec<(String, u64)> = Vec::new();
        // SAFETY: the closure is a local handed on by move, called within the call alone, and the
        // group is live for it.
        unsafe {
            let mut closure: wz_capi_c_owned_closure_member_t = std::mem::zeroed();
            let context = (&raw mut members).cast::<c_void>();
            wz_capi_c_closure_member(&mut closure, Some(keep_member), None, context);
            let closure = (&raw mut closure).cast::<wz_capi_c_moved_closure_member_t>();
            assert_eq!(
                wz_capi_c_group_view(wz_capi_c_group_loan(&self.0), closure),
                Z_OK
            );
        }
        members.sort();
        members
    }

    /// The ids of its view.
    pub(crate) fn ids(&self) -> Vec<String> {
        self.view().into_iter().map(|(id, _)| id).collect()
    }
}

unsafe extern "C" fn keep_member(member: *const wz_capi_c_loaned_member_t, context: *mut c_void) {
    // SAFETY: the context is the members `view` hands the closure, which outlive its call; the
    // member and the id it lends are live for this one.
    unsafe {
        let mut id: z_view_string_t = std::mem::zeroed();
        assert_eq!(wz_capi_c_member_id(member, &mut id), Z_OK);
        let id = z_view_string_loan(&id);
        let bytes = std::slice::from_raw_parts(z_string_data(id).cast::<u8>(), z_string_len(id));
        let id = String::from_utf8(bytes.to_vec()).expect("an id in UTF-8");
        let members = &mut *context.cast::<Vec<(String, u64)>>();
        members.push((id, wz_capi_c_member_lease_ms(member)));
    }
}

impl Drop for Joined {
    fn drop(&mut self) {
        // SAFETY: the group this owns, let go of once.
        unsafe { wz_capi_c_group_drop((&raw mut self.0).cast::<wz_capi_c_moved_group_t>()) };
    }
}
