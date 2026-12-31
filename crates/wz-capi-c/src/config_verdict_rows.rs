// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a config, or a set of them, cannot work for, judged and answered in ROWS.
//!
//! Of a row's texts the variant's name is the stable half and the message is prose. A caller that
//! attaches each reason to the config field it is about, which is what an inspector does, reads the
//! key path as its own value beside the reason and, for a set of nodes, the node under the name it
//! gave. One that shows the verdict to a person joins the variant and the message of each finding.
//!
//! ## One handle, columns read by accessor
//!
//! The rows live in an owned handle and are read one column at a time, the way
//! the group doors read a member. A result struct of strings was the other
//! shape, and it would have made every future column a layout change; an
//! accessor per column makes a new one a new symbol, which is the ABI event
//! `capi_c_abi_pin.py` already watches for and the header already says how to
//! probe. Nothing here copies text to the caller: a `z_view_string_t` borrows
//! from the handle and is valid until the handle is dropped.
//!
//! ## What a row is
//!
//! A verdict is a list of findings, and a finding can point at several places
//! (`Unreachable` at the three keys that could have given a node a peer, a
//! listen collision at every node that claims the address). The table is FLAT:
//! one row per (finding, site), the finding's own columns repeated. A caller
//! that wants defects rather than places reads `finding_count` and groups on
//! `row_finding`; a caller that wants places reads the rows. Neither has to
//! guess which rows belong together.
//!
//! ## A refusal is a row too
//!
//! A config that cannot be READ never reaches the defect list. It is an error
//! code AND rows: one per refusal, with the key at fault as a column. The set
//! door reports EVERY refusal in the call rather than the first, because a
//! caller with eight configs and a bad key in two of them should not have to
//! fix and re-ask to learn about the second. The return code is the first
//! refusal's; the verdict itself is not produced, since a verdict over a
//! subset is a different verdict.
//!
//! ## The names are the caller's
//!
//! `names` is parallel to `configs`. A null array, or a null entry, leaves that
//! node to the default (its `id`, else `node[<index>]`). A name is a label and
//! not an identity: two nodes given one name are still two nodes.

#![allow(non_camel_case_types)]

use std::ffi::{c_char, CStr};

use wz_open_plan::zenoh_config::{
    positional_node_name, validate_labelled_topology, LabelledNode, TopologyDefect, ZenohNodeConfig,
};
use wz_open_plan::zenoh_config_finding::{prose_of, BlamedSite, Finding};
use wz_session_core::bounded::{heap_box, heap_rows, heap_text_copy, push_heap_row, CapacityFull};

use crate::abi::{z_loaned_config_t, z_view_string_t, Handle};
use crate::config_verdict::{node_config, DoorRefusal, Refusal};
use crate::ffi::{guard_val, guarded};
use crate::result::{ZResult, WZ_CAPI_C_E_FULL, Z_EINVAL, Z_ENULL, Z_OK};
use crate::string::view_string_over;

/// One row of the flat table: which finding, and which of its sites.
#[derive(Clone, Copy)]
struct Row {
    finding: usize,
    site: usize,
}

/// What a verdict handle holds. Immutable once built, which is what lets a
/// view borrow from it for the handle's whole life.
struct VerdictState {
    findings: Vec<Finding>,
    rows: Vec<Row>,
}

impl VerdictState {
    /// Flatten `findings` into rows. A finding always has at least one site
    /// (`Finding::sites` is never empty), so none is dropped by the flattening.
    fn new(findings: Vec<Finding>) -> Result<Self, CapacityFull<()>> {
        let mut rows = heap_rows(findings.iter().map(|f| f.sites.len()).sum())?;
        for (finding, f) in findings.iter().enumerate() {
            rows.extend((0..f.sites.len()).map(|site| Row { finding, site }));
        }
        Ok(Self { findings, rows })
    }

    fn row(&self, index: usize) -> Option<(&Finding, &BlamedSite)> {
        let row = self.rows.get(index)?;
        let finding = &self.findings[row.finding];
        Some((finding, &finding.sites[row.site]))
    }
}

/// An owned verdict. One handle; wz's own type, so there is no upstream size
/// to pad to.
#[repr(C)]
pub struct wz_capi_c_owned_config_verdict_t {
    pub(crate) handle: Handle,
}

/// A loaned verdict — the same layout, so `loan` is a pointer cast.
#[repr(C)]
pub struct wz_capi_c_loaned_config_verdict_t {
    pub(crate) handle: Handle,
}

/// A moved verdict.
#[repr(C)]
pub struct wz_capi_c_moved_config_verdict_t {
    pub(crate) _this: wz_capi_c_owned_config_verdict_t,
}

crate::abi::owned_type!(handle wz_capi_c_owned_config_verdict_t, wz_capi_c_moved_config_verdict_t);

impl wz_capi_c_owned_config_verdict_t {
    pub(crate) fn null_value() -> Self {
        Self {
            handle: std::ptr::null_mut(),
        }
    }

    fn adopt(state: VerdictState) -> Result<Self, CapacityFull<()>> {
        Ok(Self {
            handle: Box::into_raw(heap_box(|| state)?) as Handle,
        })
    }
}

/// # Safety
/// `this_` must be null or a valid loaned verdict.
unsafe fn verdict_state<'a>(
    this_: *const wz_capi_c_loaned_config_verdict_t,
) -> Option<&'a VerdictState> {
    if this_.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    let handle = unsafe { (*this_).handle };
    // SAFETY: a live `VerdictState` this crate boxed.
    (!handle.is_null()).then(|| unsafe { &*(handle as *const VerdictState) })
}

/// Park the rows in `out`, and hand `code` back so a door can `return` this.
///
/// Rows the heap has no room for, here or where they were made, leave the
/// gravestone and no part of the table: a list cut short would read as the
/// whole one. A clean `code` is then `WZ_CAPI_C_E_FULL`; a refusal keeps its own,
/// which is the answer its rows explain.
///
/// # Safety
/// `out` must be valid and writable.
pub(crate) unsafe fn publish(
    out: *mut wz_capi_c_owned_config_verdict_t,
    findings: Result<Vec<Finding>, CapacityFull<()>>,
    code: ZResult,
) -> ZResult {
    let made = findings
        .and_then(VerdictState::new)
        .and_then(wz_capi_c_owned_config_verdict_t::adopt);
    let (verdict, code) = match made {
        Ok(verdict) => (verdict, code),
        Err(CapacityFull(())) => (
            wz_capi_c_owned_config_verdict_t::null_value(),
            if code == Z_OK { WZ_CAPI_C_E_FULL } else { code },
        ),
    };
    // SAFETY: the caller's contract.
    unsafe { *out = verdict };
    code
}

/// What each of `defects` is as a finding, in their order.
fn findings_of<D>(
    defects: &[D],
    finding: impl Fn(&D) -> Result<Finding, CapacityFull<()>>,
) -> Result<Vec<Finding>, CapacityFull<()>> {
    let mut findings = heap_rows(defects.len())?;
    for defect in defects {
        findings.push(finding(defect)?);
    }
    Ok(findings)
}

/// The refusals of one call, in the order they were met.
///
/// The code is the FIRST refusal's, so a caller branching on it sees the same
/// answer whether it was told about one refusal or eight; the rows carry the
/// rest.
pub(crate) struct Refused {
    /// A row for each, or the refusal of the heap when one had no room.
    findings: Result<Vec<Finding>, CapacityFull<()>>,
    /// `Z_OK` while nothing is refused; no refusal has that code.
    code: ZResult,
}

impl Refused {
    pub(crate) fn new() -> Self {
        Self {
            findings: Ok(Vec::new()),
            code: Z_OK,
        }
    }

    /// One more refusal: its `code`, and the row that says it.
    pub(crate) fn add(&mut self, code: ZResult, finding: Result<Finding, CapacityFull<()>>) {
        if self.code == Z_OK {
            self.code = code;
        }
        let kept = match (&mut self.findings, finding) {
            (Ok(rows), Ok(finding)) => push_heap_row(rows, finding).is_ok(),
            _ => false,
        };
        if !kept {
            self.findings = Err(CapacityFull(()));
        }
    }

    /// One more refusal, of node `index`: under `label`, or by its position
    /// when the caller gave none.
    fn add_node(&mut self, refusal: &Refusal, label: Option<&str>, index: usize) {
        let finding = match label {
            Some(name) => refusal.finding(Some(name)),
            None => {
                prose_of(&positional_node_name(index)).and_then(|name| refusal.finding(Some(&name)))
            }
        };
        self.add(refusal.code(), finding);
    }

    pub(crate) fn any(&self) -> bool {
        self.code != Z_OK
    }

    /// Answer the call through `out`: the refusals when there is any, else what
    /// was `judged`. A heap that ran out while judging leaves no list of the
    /// refusals met before it either, since it would not be all of them.
    ///
    /// # Safety
    /// `out` must be valid and writable.
    pub(crate) unsafe fn answer(
        self,
        out: *mut wz_capi_c_owned_config_verdict_t,
        judged: Result<Vec<Finding>, CapacityFull<()>>,
    ) -> ZResult {
        let findings = if self.any() {
            judged.and(self.findings)
        } else {
            judged
        };
        // SAFETY: the caller's contract.
        unsafe { publish(out, findings, self.code) }
    }
}

/// Every reason this config cannot work, judged as a STOCK zenohd would: every
/// link scheme zenoh carries is assumed available, which is the right question
/// about a config written FOR a zenoh node. To ask whether THIS library could
/// open it, use [`wz_capi_c_config_validate_for_build`]; the two differ by the
/// `ProtocolNotCompiledIn` verdict alone.
///
/// A config that cannot be read answers its refusal's code and ONE refusal row.
///
/// # Safety
/// `config` must be null or a valid loaned config; `out` must be valid and
/// writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_validate(
    config: *const z_loaned_config_t,
    out: *mut wz_capi_c_owned_config_verdict_t,
) -> ZResult {
    // SAFETY: the caller's contract, forwarded whole.
    unsafe { validate_into(config, out, false) }
}

/// [`wz_capi_c_config_validate`], plus the one verdict that depends on who is
/// reading: `ProtocolNotCompiledIn` for an endpoint whose scheme this library
/// was not compiled with. The schemes are read from the engine the build has
/// (`crate::session::link_schemes`).
///
/// # Safety
/// As [`wz_capi_c_config_validate`].
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_validate_for_build(
    config: *const z_loaned_config_t,
    out: *mut wz_capi_c_owned_config_verdict_t,
) -> ZResult {
    // SAFETY: the caller's contract, forwarded whole.
    unsafe { validate_into(config, out, true) }
}

/// The shared body of the two single-node doors, which differ by ONE argument
/// to `validate_for_build`.
///
/// # Safety
/// As the callers'.
unsafe fn validate_into(
    config: *const z_loaned_config_t,
    out: *mut wz_capi_c_owned_config_verdict_t,
    for_this_build: bool,
) -> ZResult {
    guarded(|| {
        if out.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *out = wz_capi_c_owned_config_verdict_t::null_value() };
        // SAFETY: the caller's contract.
        match unsafe { node_config(config) } {
            Ok(node) => {
                let schemes = for_this_build.then(crate::session::link_schemes);
                let findings = findings_of(&node.validate_for_build(schemes), |defect| {
                    defect.finding(None)
                });
                // SAFETY: checked non-null above.
                unsafe { publish(out, findings, Z_OK) }
            }
            Err(refusal) => {
                let mut refused = Refused::new();
                refused.add(refusal.code(), refusal.finding(None));
                // SAFETY: checked non-null above.
                unsafe { refused.answer(out, Ok(Vec::new())) }
            }
        }
    })
}

/// Every reason this SET of configs cannot work together, with the nodes under
/// the caller's names: a node dialling an endpoint nobody listens on, two nodes
/// claiming one address, a set in which nothing accepts. Each node starts
/// cleanly and nothing attaches.
///
/// `configs` is an array of `count` loaned configs. `names` is NULL, or an
/// array of `count` entries each NULL or a NUL-terminated, non-empty UTF-8
/// name. `external` is NULL or an array of `external_count` NUL-terminated
/// UTF-8 endpoint strings, the addresses of nodes this deployment does not
/// own; zero of them is the closed reading, in which every dial out of the set
/// is dangling.
///
/// Every refusal in the call is reported, in argument order, and the verdict
/// is not produced if there is any.
///
/// # Safety
/// `configs` must be null or valid for `count` loaned-config pointers, each
/// null or valid; `names` null or valid for `count` C-string pointers, each
/// null or valid; `external` null or valid for `external_count` C-string
/// pointers; `out` valid and writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_validate_topology(
    configs: *const *const z_loaned_config_t,
    names: *const *const c_char,
    count: usize,
    external: *const *const c_char,
    external_count: usize,
    out: *mut wz_capi_c_owned_config_verdict_t,
) -> ZResult {
    guarded(|| {
        if out.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        unsafe { *out = wz_capi_c_owned_config_verdict_t::null_value() };
        if (configs.is_null() && count != 0) || (external.is_null() && external_count != 0) {
            return Z_ENULL;
        }
        let mut refused = Refused::new();
        // SAFETY: the caller's contract, with the null arrays answered above.
        let judged = unsafe {
            topology_findings(
                configs,
                names,
                count,
                external,
                external_count,
                &mut refused,
            )
        };
        // SAFETY: checked non-null above.
        unsafe { refused.answer(out, judged) }
    })
}

/// The defects of a set of configs as rows, or none of them when anything of
/// the call is `refused`.
///
/// # Safety
/// As [`wz_capi_c_config_validate_topology`], with `configs` and `external`
/// not null when their counts are not zero.
unsafe fn topology_findings(
    configs: *const *const z_loaned_config_t,
    names: *const *const c_char,
    count: usize,
    external: *const *const c_char,
    external_count: usize,
    refused: &mut Refused,
) -> Result<Vec<Finding>, CapacityFull<()>> {
    // The names first, so a refusal about a config can carry the name it
    // would have had.
    let mut labels: Vec<Option<String>> = heap_rows(count)?;
    for index in 0..count {
        let raw = if names.is_null() {
            std::ptr::null()
        } else {
            // SAFETY: the caller's contract bounds `names` at `count`.
            unsafe { *names.add(index) }
        };
        if raw.is_null() {
            labels.push(None);
            continue;
        }
        // SAFETY: a NUL-terminated string, by the caller's contract.
        let unusable = match unsafe { CStr::from_ptr(raw) }.to_str() {
            Ok("") => DoorRefusal::NameEmpty { index },
            Ok(name) => {
                labels.push(Some(heap_text_copy(name).ok_or(CapacityFull(()))?));
                continue;
            }
            Err(_) => DoorRefusal::NameNotUtf8 { index },
        };
        refused.add_node(&Refusal::Door(unusable), None, index);
        labels.push(None);
    }

    let mut nodes: Vec<ZenohNodeConfig> = heap_rows(count)?;
    for (index, label) in labels.iter().enumerate() {
        // SAFETY: the caller's contract bounds `configs` at `count`.
        let entry = unsafe { *configs.add(index) };
        // SAFETY: each element is null or a valid loaned config.
        match unsafe { node_config(entry) } {
            Ok(node) => nodes.push(node),
            Err(refusal) => refused.add_node(&refusal, label.as_deref(), index),
        }
    }

    let mut outside: Vec<String> = heap_rows(external_count)?;
    for index in 0..external_count {
        // SAFETY: the caller's contract bounds `external` at its count.
        let raw = unsafe { *external.add(index) };
        let unusable = if raw.is_null() {
            DoorRefusal::NoExternal { index }
        } else {
            // SAFETY: a NUL-terminated string, by the caller's contract.
            match unsafe { CStr::from_ptr(raw) }.to_str() {
                Ok(text) => {
                    outside.push(heap_text_copy(text).ok_or(CapacityFull(()))?);
                    continue;
                }
                // NOT lossy-decoded: an endpoint is matched by STRING, and a
                // replacement character would compare unequal to what was meant
                // while looking plausible in the rows.
                Err(_) => DoorRefusal::ExternalNotUtf8 { index },
            }
        };
        let refusal = Refusal::Door(unusable);
        refused.add(refusal.code(), refusal.finding(None));
    }

    if refused.any() {
        return Ok(Vec::new());
    }
    // Nothing was refused, so every label stands beside its own node.
    let mut labelled: Vec<LabelledNode<'_>> = heap_rows(nodes.len())?;
    for (config, label) in nodes.iter().zip(&labels) {
        labelled.push(LabelledNode::new(label.as_deref(), config));
    }
    findings_of(
        &validate_labelled_topology(&labelled, &outside).defects,
        TopologyDefect::finding,
    )
}

/// How many rows the verdict has; 0 for a null verdict.
///
/// # Safety
/// `this_` null or a valid loaned verdict.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_verdict_get_row_count(
    this_: *const wz_capi_c_loaned_config_verdict_t,
) -> usize {
    guard_val(0, || {
        // SAFETY: the caller's contract.
        unsafe { verdict_state(this_) }.map_or(0, |state| state.rows.len())
    })
}

/// How many findings the verdict has: the count of defects, which is the count
/// of defects. 0 for a null verdict.
///
/// # Safety
/// `this_` null or a valid loaned verdict.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_verdict_get_finding_count(
    this_: *const wz_capi_c_loaned_config_verdict_t,
) -> usize {
    guard_val(0, || {
        // SAFETY: the caller's contract.
        unsafe { verdict_state(this_) }.map_or(0, |state| state.findings.len())
    })
}

/// Which finding row `index` belongs to, counted from 0 in the order the
/// findings were reported. Rows of one finding are adjacent and share this.
///
/// `Z_ENULL` for a null verdict or a null `out`, `Z_EINVAL` for an `index`
/// past the end.
///
/// # Safety
/// `this_` null or a valid loaned verdict; `out` null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_verdict_get_row_finding(
    this_: *const wz_capi_c_loaned_config_verdict_t,
    index: usize,
    out: *mut usize,
) -> ZResult {
    guarded(|| {
        if out.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let Some(state) = (unsafe { verdict_state(this_) }) else {
            return Z_ENULL;
        };
        let Some(row) = state.rows.get(index) else {
            return Z_EINVAL;
        };
        // SAFETY: checked non-null above.
        unsafe { *out = row.finding };
        Z_OK
    })
}

/// A column every row has, as a view. `Z_ENULL` / `Z_EINVAL` as for
/// `wz_capi_c_config_verdict_get_row_finding`, and an empty view with them.
///
/// # Safety
/// `this_` null or a valid loaned verdict; `out` null or writable.
unsafe fn required_view(
    this_: *const wz_capi_c_loaned_config_verdict_t,
    index: usize,
    out: *mut z_view_string_t,
    pick: impl FnOnce(&Finding) -> &str,
) -> ZResult {
    guarded(|| {
        if out.is_null() {
            return Z_ENULL;
        }
        // SAFETY: the caller's contract.
        let found = unsafe { verdict_state(this_) }.map(|state| state.row(index));
        let (text, code) = match found {
            None => ("", Z_ENULL),
            Some(None) => ("", Z_EINVAL),
            Some(Some((finding, _))) => (pick(finding), Z_OK),
        };
        // SAFETY: checked non-null above.
        unsafe { *out = view_string_over(text) };
        code
    })
}

/// A column a row may lack, as a view: `false`, with an empty view, when this
/// row has no value for it (or the verdict or index is not valid).
///
/// # Safety
/// `this_` null or a valid loaned verdict; `out` null or writable.
unsafe fn optional_view(
    this_: *const wz_capi_c_loaned_config_verdict_t,
    index: usize,
    out: *mut z_view_string_t,
    pick: impl for<'a> FnOnce(&'a Finding, &'a BlamedSite) -> Option<&'a str>,
) -> bool {
    guard_val(false, || {
        if out.is_null() {
            return false;
        }
        // SAFETY: the caller's contract.
        let text = unsafe { verdict_state(this_) }
            .and_then(|state| state.row(index))
            .and_then(|(finding, site)| pick(finding, site));
        // SAFETY: checked non-null above.
        unsafe { *out = view_string_over(text.unwrap_or("")) };
        text.is_some()
    })
}

/// The finding's variant name — the stable half, the one to branch on.
///
/// # Safety
/// As `wz_capi_c_config_verdict_get_row_finding`, with `out` a `z_view_string_t`.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_verdict_get_row_variant(
    this_: *const wz_capi_c_loaned_config_verdict_t,
    index: usize,
    out: *mut z_view_string_t,
) -> ZResult {
    // SAFETY: the caller's contract, forwarded whole.
    unsafe { required_view(this_, index, out, |finding| finding.variant.as_str()) }
}

/// The finding's prose — for showing, not branching: it may be reworded in any
/// release.
///
/// # Safety
/// As `wz_capi_c_config_verdict_get_row_variant`.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_verdict_get_row_message(
    this_: *const wz_capi_c_loaned_config_verdict_t,
    index: usize,
    out: *mut z_view_string_t,
) -> ZResult {
    // SAFETY: the caller's contract, forwarded whole.
    unsafe { required_view(this_, index, out, |finding| finding.message.as_str()) }
}

/// The node this row is about, under the name the caller gave it. `false`,
/// with an empty view, when the row is about no node: a config judged on its
/// own, or a declaration typed at argv.
///
/// # Safety
/// As `wz_capi_c_config_verdict_get_row_variant`.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_verdict_get_row_node(
    this_: *const wz_capi_c_loaned_config_verdict_t,
    index: usize,
    out: *mut z_view_string_t,
) -> bool {
    // SAFETY: the caller's contract, forwarded whole.
    unsafe { optional_view(this_, index, out, |_, site| site.node.as_deref()) }
}

/// The config key path this row is about, `/`-separated as zenoh spells it.
/// `false`, with an empty view, when the row is about no key: the document was
/// not JSON5, or the finding is about an endpoint declared at argv.
///
/// # Safety
/// As `wz_capi_c_config_verdict_get_row_variant`.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_verdict_get_row_key(
    this_: *const wz_capi_c_loaned_config_verdict_t,
    index: usize,
    out: *mut z_view_string_t,
) -> bool {
    // SAFETY: the caller's contract, forwarded whole.
    unsafe { optional_view(this_, index, out, |_, site| site.key.as_deref()) }
}

/// The endpoint the finding is about, as given. `false`, with an empty view,
/// when it is not about one.
///
/// # Safety
/// As `wz_capi_c_config_verdict_get_row_variant`.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_verdict_get_row_endpoint(
    this_: *const wz_capi_c_loaned_config_verdict_t,
    index: usize,
    out: *mut z_view_string_t,
) -> bool {
    // SAFETY: the caller's contract, forwarded whole.
    unsafe { optional_view(this_, index, out, |finding, _| finding.endpoint.as_deref()) }
}

/// Borrow a verdict.
///
/// # Safety
/// `this_` null or a valid owned verdict.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_verdict_loan(
    this_: *const wz_capi_c_owned_config_verdict_t,
) -> *const wz_capi_c_loaned_config_verdict_t {
    this_ as *const wz_capi_c_loaned_config_verdict_t
}

/// Release a verdict, and with it every view read from it. A second drop is a
/// no-op.
///
/// # Safety
/// `this_` null or a valid moved verdict.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_config_verdict_drop(
    this_: *mut wz_capi_c_moved_config_verdict_t,
) {
    crate::abi::owned_row!(
        drop wz_capi_c_owned_config_verdict_t,
        wz_capi_c_moved_config_verdict_t,
        wz_capi_c_internal_config_verdict_null,
        wz_capi_c_internal_config_verdict_check,
        wz_capi_c_config_verdict_drop,
    );
    let _ = guarded(|| {
        // SAFETY: the caller's contract; a live handle is a leaked `Box<VerdictState>`.
        unsafe {
            crate::abi::retire(this_, |v| {
                drop(Box::from_raw(v.handle as *mut VerdictState))
            })
        };
        Z_OK
    });
}

/// Write the gravestone.
///
/// # Safety
/// `this_` null or writable.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_internal_config_verdict_null(
    this_: *mut wz_capi_c_owned_config_verdict_t,
) {
    if !this_.is_null() {
        // SAFETY: the caller's contract.
        unsafe { *this_ = wz_capi_c_owned_config_verdict_t::null_value() };
    }
}

/// Whether the slot holds a verdict.
///
/// # Safety
/// `this_` null or a valid owned verdict.
#[no_mangle]
pub unsafe extern "C" fn wz_capi_c_internal_config_verdict_check(
    this_: *const wz_capi_c_owned_config_verdict_t,
) -> bool {
    // SAFETY: the caller's contract.
    !this_.is_null() && !unsafe { (*this_).handle }.is_null()
}

// `pub(crate)` so the tests that reach every defect through the doors read their answers here.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    use std::ffi::CString;
    use std::fmt::{Debug, Display};

    use wz_host_test_support::heap_count::refused_at;
    use wz_open_plan::zenoh_config::{validate_topology_with_external, ConfigDefect};
    use wz_open_plan::zenoh_config_finding::write_variant_name;

    use crate::abi::z_owned_config_t;
    use crate::config::z_config_loan;
    use crate::config_verdict::tests::config_of;
    use crate::heap_refusal_tests::each_refused;
    use crate::result::Z_EPARSE;

    /// The rows of a verdict, with each allocation they ask for refused alone:
    /// a gravestone and no part of the table, `WZ_CAPI_C_E_FULL` where the code was
    /// clean and the refusal's own code where it was one. The rows are whole
    /// once nothing is refused.
    #[test]
    fn a_full_heap_is_answered_by_the_rows_of_a_verdict() {
        let defects = [ConfigDefect::Unreachable, ConfigDefect::ZeroLease];
        let asked = each_refused(|given| {
            // SAFETY: a zeroed owned verdict is this ABI's gravestone.
            let mut out = unsafe { null_verdict() };
            let (code, reached) = refused_at(given, || {
                let findings = findings_of(&defects, |defect| defect.finding(None));
                // SAFETY: a writable verdict of the test's own.
                unsafe { Refused::new().answer(&mut out, findings) }
            });
            assert_eq!(out.handle.is_null(), reached, "allocation {given}");
            // SAFETY: the door wrote a gravestone or a live verdict.
            let rows = unsafe { rows_of(&out) };
            // SAFETY: as above.
            unsafe { drop_verdict(&mut out) };
            // Three keys could have given the node a peer, one holds the lease.
            let answer = if reached {
                (WZ_CAPI_C_E_FULL, 0)
            } else {
                (Z_OK, 4)
            };
            assert_eq!((code, rows.len()), answer, "allocation {given}");
            reached
        });
        assert!(asked > 4, "each row's texts are asked for: {asked}");

        let refusal = Refusal::Door(DoorRefusal::NameNotUtf8 { index: 2 });
        let asked = each_refused(|given| {
            // SAFETY: a zeroed owned verdict is this ABI's gravestone.
            let mut out = unsafe { null_verdict() };
            let (code, reached) = refused_at(given, || {
                let mut refused = Refused::new();
                refused.add_node(&refusal, None, 2);
                refused.add_node(&refusal, Some("edge"), 3);
                // SAFETY: a writable verdict of the test's own.
                unsafe { refused.answer(&mut out, Ok(Vec::new())) }
            });
            // SAFETY: the door wrote a gravestone or a live verdict.
            let rows = unsafe { rows_of(&out) };
            // SAFETY: as above.
            unsafe { drop_verdict(&mut out) };
            let nodes: Vec<Option<&str>> = rows.iter().map(|row| row.node.as_deref()).collect();
            let whole = [Some("node[2]"), Some("edge")];
            let answer = if reached { &whole[..0] } else { &whole[..] };
            assert_eq!((code, &nodes[..]), (Z_EPARSE, answer), "allocation {given}");
            reached
        });
        assert!(asked > 4, "each row's texts are asked for: {asked}");
    }

    /// A heap that ran out after a refusal was met answers the refusal's code
    /// and none of its rows, since what else was refused is not known.
    #[test]
    fn a_judgement_with_no_room_leaves_the_refusals_before_it_without_rows() {
        let refusal = Refusal::Door(DoorRefusal::NoExternal { index: 0 });
        let mut refused = Refused::new();
        refused.add(refusal.code(), refusal.finding(None));
        // SAFETY: a zeroed owned verdict is this ABI's gravestone.
        let mut out = unsafe { null_verdict() };
        // SAFETY: a writable verdict of the test's own.
        let code = unsafe { refused.answer(&mut out, Err(CapacityFull(()))) };
        assert_eq!((code, out.handle.is_null()), (Z_ENULL, true));
    }

    /// One row as a C caller reads it, a column at a time.
    #[derive(Debug, PartialEq)]
    struct RowView {
        finding: usize,
        variant: String,
        message: String,
        node: Option<String>,
        key: Option<String>,
        endpoint: Option<String>,
    }

    /// A view's text. A view borrows from the verdict, so this copies it out
    /// before the verdict can be dropped.
    unsafe fn text_of(view: &z_view_string_t) -> String {
        // SAFETY: a view this crate wrote over live text `len` bytes long.
        let bytes = unsafe { std::slice::from_raw_parts(view.ptr, view.len) };
        String::from_utf8(bytes.to_vec()).expect("wz emits UTF-8")
    }

    unsafe fn empty_view() -> z_view_string_t {
        // SAFETY: a zeroed view is a placeholder every door below overwrites
        // before anything reads it.
        unsafe { std::mem::zeroed() }
    }

    /// Read every row through the accessors, the way a C caller walks them.
    unsafe fn rows_of(verdict: &wz_capi_c_owned_config_verdict_t) -> Vec<RowView> {
        // SAFETY: a live owned verdict.
        let loaned = unsafe { wz_capi_c_config_verdict_loan(verdict) };
        // SAFETY: as above.
        let len = unsafe { wz_capi_c_config_verdict_get_row_count(loaned) };
        (0..len)
            .map(|index| {
                // SAFETY: `index` is below the length the same verdict reported.
                unsafe {
                    let mut finding = 0usize;
                    assert_eq!(
                        wz_capi_c_config_verdict_get_row_finding(loaned, index, &mut finding),
                        Z_OK
                    );
                    let (mut variant, mut message) = (empty_view(), empty_view());
                    assert_eq!(
                        wz_capi_c_config_verdict_get_row_variant(loaned, index, &mut variant),
                        Z_OK
                    );
                    assert_eq!(
                        wz_capi_c_config_verdict_get_row_message(loaned, index, &mut message),
                        Z_OK
                    );
                    let optional = |door: unsafe extern "C" fn(
                        *const wz_capi_c_loaned_config_verdict_t,
                        usize,
                        *mut z_view_string_t,
                    ) -> bool| {
                        let mut view = empty_view();
                        let present = door(loaned, index, &mut view);
                        let text = text_of(&view);
                        // The contract: absent is `false` WITH an empty view,
                        // and present is never a way of saying nothing.
                        assert_eq!(present, !text.is_empty(), "presence and text disagree");
                        present.then_some(text)
                    };
                    RowView {
                        finding,
                        variant: text_of(&variant),
                        message: text_of(&message),
                        node: optional(wz_capi_c_config_verdict_get_row_node),
                        key: optional(wz_capi_c_config_verdict_get_row_key),
                        endpoint: optional(wz_capi_c_config_verdict_get_row_endpoint),
                    }
                }
            })
            .collect()
    }

    unsafe fn drop_verdict(verdict: &mut wz_capi_c_owned_config_verdict_t) {
        // SAFETY: a live owned verdict; the moved shape is the same slot.
        unsafe {
            wz_capi_c_config_verdict_drop(
                (verdict as *mut wz_capi_c_owned_config_verdict_t)
                    .cast::<wz_capi_c_moved_config_verdict_t>(),
            )
        };
    }

    unsafe fn null_verdict() -> wz_capi_c_owned_config_verdict_t {
        // SAFETY: a zeroed owned verdict is this ABI's gravestone.
        unsafe { std::mem::zeroed() }
    }

    /// Ask a single-config row door.
    unsafe fn ask_rows(
        door: unsafe extern "C" fn(
            *const z_loaned_config_t,
            *mut wz_capi_c_owned_config_verdict_t,
        ) -> ZResult,
        entries: &[(&str, &str)],
    ) -> (ZResult, Vec<RowView>) {
        // SAFETY: the caller's fixture.
        let cfg = unsafe { config_of(entries) };
        // SAFETY: a zeroed owned verdict is this ABI's gravestone.
        let mut out = unsafe { null_verdict() };
        // SAFETY: a live owned config and a writable out slot.
        let rc = unsafe { door(z_config_loan(&cfg), &mut out) };
        // SAFETY: the door wrote a gravestone or a live verdict.
        let rows = unsafe { rows_of(&out) };
        // SAFETY: as above.
        unsafe { drop_verdict(&mut out) };
        (rc, rows)
    }

    /// Ask the row topology door about a set, with optional names and external
    /// listeners. `names` is one entry per node: `Some(bytes)` or `None` for a
    /// NULL entry.
    unsafe fn ask_topology_rows(
        nodes: &[Vec<(&str, &str)>],
        names: Option<&[Option<Vec<u8>>]>,
        external: &[Vec<u8>],
    ) -> (ZResult, Vec<RowView>) {
        let configs: Vec<z_owned_config_t> = nodes
            .iter()
            // SAFETY: the caller's fixtures.
            .map(|n| unsafe { config_of(n) })
            .collect();
        let loaned: Vec<*const z_loaned_config_t> = configs
            .iter()
            // SAFETY: each is a live owned config.
            .map(|c| unsafe { z_config_loan(c) })
            .collect();
        let owned_names: Option<Vec<Option<CString>>> = names.map(|all| {
            all.iter()
                .map(|n| n.as_ref().map(|b| CString::new(b.clone()).expect("no NUL")))
                .collect()
        });
        let name_ptrs: Option<Vec<*const c_char>> = owned_names.as_ref().map(|all| {
            all.iter()
                .map(|n| n.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()))
                .collect()
        });
        let owned_ext: Vec<CString> = external
            .iter()
            .map(|e| CString::new(e.clone()).expect("no NUL"))
            .collect();
        let ext: Vec<*const c_char> = owned_ext.iter().map(|c| c.as_ptr()).collect();
        // SAFETY: a zeroed owned verdict is this ABI's gravestone.
        let mut out = unsafe { null_verdict() };
        // SAFETY: every array is valid for its own length; `out` is writable.
        let rc = unsafe {
            wz_capi_c_config_validate_topology(
                loaned.as_ptr(),
                name_ptrs.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
                loaned.len(),
                ext.as_ptr(),
                ext.len(),
                &mut out,
            )
        };
        // SAFETY: the door wrote a gravestone or a live verdict.
        let rows = unsafe { rows_of(&out) };
        // SAFETY: as above.
        unsafe { drop_verdict(&mut out) };
        (rc, rows)
    }

    fn bytes(text: &str) -> Vec<u8> {
        text.as_bytes().to_vec()
    }

    /// The findings of `rows` in their order, a line for each: `<variant>: <message>`.
    fn lines_of(rows: &[RowView]) -> String {
        let mut lines: Vec<String> = Vec::new();
        for row in rows {
            // Numbered from zero, in order, and a row for each place of one.
            if row.finding == lines.len() {
                lines.push(format!("{}: {}", row.variant, row.message));
            }
        }
        assert_eq!(rows.last().map_or(0, |r| r.finding + 1), lines.len());
        lines.join("\n")
    }

    /// Ask a single-config door: its answer, and its findings a line each.
    pub(crate) unsafe fn ask_lines(
        door: unsafe extern "C" fn(
            *const z_loaned_config_t,
            *mut wz_capi_c_owned_config_verdict_t,
        ) -> ZResult,
        entries: &[(&str, &str)],
    ) -> (ZResult, String) {
        // SAFETY: the caller's.
        let (code, rows) = unsafe { ask_rows(door, entries) };
        (code, lines_of(&rows))
    }

    /// Ask the set's door, its nodes named by the library: its answer, and its findings a line each.
    pub(crate) fn topology_lines(
        nodes: &[Vec<(&str, &str)>],
        external: &[&str],
    ) -> (ZResult, String) {
        let external: Vec<Vec<u8>> = external.iter().map(|endpoint| bytes(endpoint)).collect();
        // SAFETY: the fixtures and doors are the test's own.
        let (code, rows) = unsafe { ask_topology_rows(nodes, None, &external) };
        (code, lines_of(&rows))
    }

    /// What `defects` say of themselves, a line for each.
    fn said_by<D: Debug + Display>(defects: &[D]) -> String {
        let lines = defects.iter().map(|defect| {
            let mut line = String::new();
            write_variant_name(defect, &mut line);
            format!("{line}: {defect}")
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    /// The config of `entries`, read as every door reads one.
    fn read_node(entries: &[(&str, &str)]) -> ZenohNodeConfig {
        // SAFETY: the test's own fixture, live for the read.
        unsafe { node_config(z_config_loan(&config_of(entries))) }.expect("a config wz reads")
    }

    /// The domain's verdict of the set `nodes` beside the listeners of `external`, a line a defect.
    fn said_of_set(nodes: &[Vec<(&str, &str)>], external: &[&str]) -> String {
        let nodes: Vec<ZenohNodeConfig> = nodes.iter().map(|node| read_node(node)).collect();
        let external: Vec<String> = external.iter().map(|&endpoint| endpoint.into()).collect();
        said_by(&validate_topology_with_external(&nodes, &external).defects)
    }

    /// The findings are the domain's own verdict, whole and in its order. Turned red by a defect
    /// dropped, moved or reworded on its way to the rows.
    fn assert_says(rows: &[RowView], verdict: &str) {
        assert!(!verdict.is_empty(), "a verdict of nothing holds nothing");
        assert_eq!(lines_of(rows), verdict);
    }

    /// Ask 1 — the key path is its own column, and for a defect found
    /// in a config it sits next to the endpoint it is about.
    #[test]
    fn a_defect_in_one_config_names_the_key_it_is_about() {
        let entries = [
            ("listen/endpoints", "[\"nonsense\"]"),
            ("connect/endpoints", "[\"also-bad\"]"),
        ];
        // SAFETY: the fixtures and doors are this test's own.
        let (rc, rows) = unsafe { ask_rows(wz_capi_c_config_validate, &entries) };
        assert_eq!(rc, Z_OK);
        assert_eq!(rows.len(), 2, "{rows:?}");
        for (row, (key, endpoint)) in rows.iter().zip([
            ("listen/endpoints", "nonsense"),
            ("connect/endpoints", "also-bad"),
        ]) {
            assert_eq!(row.variant, "MalformedEndpoint");
            assert_eq!(row.key.as_deref(), Some(key));
            assert_eq!(row.endpoint.as_deref(), Some(endpoint));
            assert_eq!(row.node, None, "a config judged alone has no name");
        }
        assert_ne!(rows[0].finding, rows[1].finding);
        assert_says(&rows, &said_by(&read_node(&entries).validate()));
    }

    /// A defect that points at several places is ONE finding and several rows,
    /// and the reader can tell.
    #[test]
    fn a_defect_that_points_at_three_keys_is_one_finding_and_three_rows() {
        let entries = [("scouting/multicast/enabled", "false")];
        // SAFETY: the fixtures and doors are this test's own.
        let (rc, rows) = unsafe { ask_rows(wz_capi_c_config_validate, &entries) };
        assert_eq!(rc, Z_OK);
        let keys: Vec<Option<&str>> = rows.iter().map(|r| r.key.as_deref()).collect();
        assert_eq!(
            keys,
            [
                Some("connect/endpoints"),
                Some("listen/endpoints"),
                Some("scouting/multicast/enabled")
            ]
        );
        assert!(rows
            .iter()
            .all(|r| r.finding == 0 && r.variant == "Unreachable"));

        // SAFETY: a live config and a writable out slot.
        let (count, ok) = unsafe {
            let cfg = config_of(&entries);
            let mut out = null_verdict();
            let rc = wz_capi_c_config_validate(z_config_loan(&cfg), &mut out);
            let count =
                wz_capi_c_config_verdict_get_finding_count(wz_capi_c_config_verdict_loan(&out));
            drop_verdict(&mut out);
            (count, rc == Z_OK)
        };
        assert!(ok);
        assert_eq!(count, 1, "three rows, one defect");
        assert_says(&rows, &said_by(&read_node(&entries).validate()));
    }

    /// The build-scoped door is the same verdict plus the one the reader adds.
    #[test]
    fn the_build_scoped_door_adds_the_schemes_this_build_lacks() {
        let listens = "[\"tcp/127.0.0.1:17701\",\"ws/127.0.0.1:17702\"]";
        let entries = [("listen/endpoints", listens)];
        // SAFETY: the fixtures and doors are this test's own.
        let (rc, stock) = unsafe { ask_rows(wz_capi_c_config_validate, &entries) };
        assert_eq!((rc, stock.len()), (Z_OK, 0), "{stock:?}");
        // SAFETY: as above.
        let (rc, build) = unsafe { ask_rows(wz_capi_c_config_validate_for_build, &entries) };
        assert_eq!(rc, Z_OK);
        let schemes = crate::session::link_schemes();
        let defects = read_node(&entries).validate_for_build(Some(schemes));
        assert_eq!(lines_of(&build), said_by(&defects));
        assert_eq!(build.is_empty(), schemes.contains(&"ws"));
    }

    /// Ask 1, verbatim: a refusal is `Z_EPARSE` AND a row whose key is
    /// its own column, so an inspector can put the reason under the field.
    #[test]
    fn a_refused_config_answers_with_the_key_at_fault_beside_the_reason() {
        let entries = [("transport/link/tx/batch_size", "131072")];
        // SAFETY: the fixtures and doors are this test's own.
        let (rc, rows) = unsafe { ask_rows(wz_capi_c_config_validate, &entries) };
        assert_eq!(rc, Z_EPARSE);
        assert_eq!(
            rows,
            vec![RowView {
                finding: 0,
                variant: String::from("OutOfRange"),
                message: String::from("transport/link/tx/batch_size value 131072 is out of range"),
                node: None,
                key: Some(String::from("transport/link/tx/batch_size")),
                endpoint: None,
            }]
        );

        // An unknown mode blames `mode`, which the reader does not put in a
        // field of the error; the key column still has it.
        // SAFETY: as above.
        let (rc, rows) = unsafe { ask_rows(wz_capi_c_config_validate, &[("mode", "\"gateway\"")]) };
        assert_eq!(rc, Z_EPARSE);
        assert_eq!(rows[0].variant, "UnknownMode");
        assert_eq!(rows[0].key.as_deref(), Some("mode"));

        // Two stored keys that cannot both be nested blame BOTH, in two rows of
        // one finding: the caller has to find what the loser conflicts with.
        // SAFETY: as above.
        let (rc, rows) = unsafe {
            ask_rows(
                wz_capi_c_config_validate,
                &[("mode", "\"client\""), ("mode/router", "\"peer\"")],
            )
        };
        assert_eq!(rc, Z_EPARSE);
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows
            .iter()
            .all(|r| r.variant == "NestConflict" && r.finding == 0));
        let mut keys: Vec<&str> = rows.iter().filter_map(|r| r.key.as_deref()).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["mode", "mode/router"]);
    }

    /// No config at all is `Z_ENULL` and a row that says so, not a silence.
    #[test]
    fn a_null_config_answers_z_enull_with_a_row() {
        type Door = unsafe extern "C" fn(
            *const z_loaned_config_t,
            *mut wz_capi_c_owned_config_verdict_t,
        ) -> ZResult;
        let doors: [Door; 2] = [
            wz_capi_c_config_validate,
            wz_capi_c_config_validate_for_build,
        ];
        for door in doors {
            // SAFETY: a null config is the case under test; `out` is writable.
            unsafe {
                let mut out = null_verdict();
                let rc = door(std::ptr::null(), &mut out);
                assert_eq!(rc, Z_ENULL);
                let rows = rows_of(&out);
                assert_eq!(rows.len(), 1, "{rows:?}");
                assert_eq!(rows[0].variant, "NoConfig");
                assert_eq!(
                    (rows[0].node.as_deref(), rows[0].key.as_deref()),
                    (None, None)
                );
                drop_verdict(&mut out);
                // A null `out` is the one case with nowhere to write.
                assert_eq!(door(std::ptr::null(), std::ptr::null_mut()), Z_ENULL);
            }
        }
    }

    /// Ask 2 — the nodes are named by the caller, and every defect
    /// spells the node the way it was named.
    #[test]
    fn a_topology_verdict_names_its_nodes_the_way_the_caller_did() {
        let nodes = vec![
            vec![
                ("mode", "\"client\""),
                ("connect/endpoints", "[\"tcp/192.0.2.9:17702\"]"),
                ("scouting/multicast/enabled", "false"),
            ],
            vec![
                ("mode", "\"router\""),
                ("listen/endpoints", "[\"tcp/192.0.2.5:17703\"]"),
                ("scouting/multicast/enabled", "false"),
            ],
        ];
        let names = [Some(bytes("edge-a")), Some(bytes("hub"))];
        // SAFETY: the fixtures and doors are this test's own.
        let (rc, rows) = unsafe { ask_topology_rows(&nodes, Some(&names), &[]) };
        assert_eq!(rc, Z_OK);
        assert_eq!(
            rows,
            vec![RowView {
                finding: 0,
                variant: String::from("DanglingConnectTarget"),
                message: rows[0].message.clone(),
                node: Some(String::from("edge-a")),
                key: Some(String::from("connect/endpoints")),
                endpoint: Some(String::from("tcp/192.0.2.9:17702")),
            }]
        );
        assert!(
            rows[0].message.starts_with("edge-a connects to"),
            "the prose names the node the same way: {}",
            rows[0].message
        );

        // The same set with no names is told by index, in the domain's own words.
        // SAFETY: as above.
        let (rc, unnamed) = unsafe { ask_topology_rows(&nodes, None, &[]) };
        assert_eq!(rc, Z_OK);
        assert_eq!(unnamed[0].node.as_deref(), Some("node[0]"));
        assert_says(&unnamed, &said_of_set(&nodes, &[]));
    }

    /// A NULL entry leaves that node to its default name, and a defect about
    /// every node lists every node.
    #[test]
    fn a_null_name_falls_back_and_a_defect_about_every_node_lists_them_all() {
        let clients = vec![
            vec![
                ("id", "\"a1\""),
                ("mode", "\"client\""),
                ("scouting/multicast/enabled", "false"),
            ],
            vec![
                ("mode", "\"client\""),
                ("scouting/multicast/enabled", "false"),
            ],
            vec![
                ("mode", "\"client\""),
                ("scouting/multicast/enabled", "false"),
            ],
        ];
        let names = [None, None, Some(bytes("west"))];
        // SAFETY: the fixtures and doors are this test's own.
        let (rc, rows) = unsafe { ask_topology_rows(&clients, Some(&names), &[]) };
        assert_eq!(rc, Z_OK);
        assert!(
            rows.iter().all(|r| r.variant == "NoNodeAccepts"),
            "{rows:?}"
        );
        let nodes: Vec<Option<&str>> = rows.iter().map(|r| r.node.as_deref()).collect();
        assert_eq!(
            nodes,
            [Some("a1"), Some("node[1]"), Some("west")],
            "id, then position, and the caller's name"
        );
        assert!(rows
            .iter()
            .all(|r| r.key.as_deref() == Some("mode") && r.finding == 0));
        assert!(rows.iter().all(|r| r.endpoint.is_none()));
    }

    /// The external-declaration defects live in argv, so they have no node and
    /// no key — and are still one row each, not none.
    #[test]
    fn an_external_declaration_is_a_row_with_no_node_and_no_key() {
        let nodes = vec![
            vec![
                ("listen/endpoints", "[\"tcp/127.0.0.1:17704\"]"),
                ("scouting/multicast/enabled", "false"),
            ],
            vec![
                ("connect/endpoints", "[\"tcp/127.0.0.1:17704\"]"),
                ("scouting/multicast/enabled", "false"),
            ],
        ];
        let external = [bytes("tcp/127.0.0.1:17999"), bytes("not-an-endpoint")];
        // SAFETY: the fixtures and doors are this test's own.
        let (rc, rows) = unsafe { ask_topology_rows(&nodes, None, &external) };
        assert_eq!(rc, Z_OK);
        let mut variants: Vec<(&str, Option<&str>)> = rows
            .iter()
            .map(|r| (r.variant.as_str(), r.endpoint.as_deref()))
            .collect();
        variants.sort_unstable();
        assert_eq!(
            variants,
            [
                ("MalformedExternalListener", Some("not-an-endpoint")),
                ("UnusedExternalListener", Some("tcp/127.0.0.1:17999")),
            ]
        );
        assert!(rows.iter().all(|r| r.node.is_none() && r.key.is_none()));

        // And the whole of it is the domain's own verdict.
        assert_says(
            &rows,
            &said_of_set(&nodes, &["tcp/127.0.0.1:17999", "not-an-endpoint"]),
        );
    }

    /// EVERY refusal in a call is reported, under the names the caller gave,
    /// and the verdict is not produced while any config is unreadable.
    #[test]
    fn every_refused_config_in_a_set_is_reported_under_its_name() {
        let nodes = vec![
            vec![("mode", "\"gateway\"")],
            vec![("listen/endpoints", "[\"tcp/127.0.0.1:17705\"]")],
            vec![("transport/link/tx/batch_size", "131072")],
        ];
        let names = [Some(bytes("west")), None, Some(bytes("east"))];
        // SAFETY: the fixtures and doors are this test's own.
        let (rc, rows) = unsafe { ask_topology_rows(&nodes, Some(&names), &[]) };
        assert_eq!(rc, Z_EPARSE, "the first refusal's code");
        assert_eq!(rows.len(), 2, "both refusals, and no verdict: {rows:?}");
        assert_eq!(
            (
                rows[0].variant.as_str(),
                rows[0].node.as_deref(),
                rows[0].key.as_deref()
            ),
            ("UnknownMode", Some("west"), Some("mode"))
        );
        assert_eq!(
            (
                rows[1].variant.as_str(),
                rows[1].node.as_deref(),
                rows[1].key.as_deref()
            ),
            (
                "OutOfRange",
                Some("east"),
                Some("transport/link/tx/batch_size")
            )
        );
        assert_ne!(rows[0].finding, rows[1].finding);
    }

    /// A caller's own arguments can be refused too, and each is a row that says
    /// which one, with its own code.
    #[test]
    fn an_unusable_argument_is_refused_by_name() {
        let pair = vec![
            vec![("scouting/multicast/enabled", "false")],
            vec![("scouting/multicast/enabled", "false")],
        ];

        // SAFETY: the fixtures and doors are this test's own.
        let (rc, rows) = unsafe { ask_topology_rows(&pair, Some(&[Some(bytes("")), None]), &[]) };
        assert_eq!(rc, Z_EINVAL, "an empty name");
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].variant, "NameEmpty");
        assert_eq!(rows[0].node.as_deref(), Some("node[0]"));

        // SAFETY: as above.
        let (rc, rows) =
            unsafe { ask_topology_rows(&pair, Some(&[None, Some(vec![0xff, 0xfe])]), &[]) };
        assert_eq!(rc, Z_EPARSE, "a name that is not UTF-8");
        assert_eq!(rows[0].variant, "NameNotUtf8");
        assert_eq!(rows[0].node.as_deref(), Some("node[1]"));

        // SAFETY: as above.
        let (rc, rows) = unsafe { ask_topology_rows(&pair, None, &[vec![0xff, 0xfe]]) };
        assert_eq!(rc, Z_EPARSE, "an external declaration that is not UTF-8");
        assert_eq!(rows[0].variant, "ExternalNotUtf8");
        assert_eq!(
            (rows[0].node.as_deref(), rows[0].key.as_deref()),
            (None, None)
        );
    }

    /// Bad arguments that leave nowhere to write, or nothing to read, are the
    /// gravestone and `Z_ENULL`.
    #[test]
    fn a_missing_array_is_z_enull_and_a_droppable_verdict() {
        // SAFETY: null arrays with a non-zero count are the case under test.
        unsafe {
            let mut out = null_verdict();
            let rc = wz_capi_c_config_validate_topology(
                std::ptr::null(),
                std::ptr::null(),
                2,
                std::ptr::null(),
                0,
                &mut out,
            );
            assert_eq!(rc, Z_ENULL);
            assert!(!wz_capi_c_internal_config_verdict_check(&out));
            drop_verdict(&mut out);

            // A count of zero is a valid question with an empty answer.
            let rc = wz_capi_c_config_validate_topology(
                std::ptr::null(),
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
                &mut out,
            );
            assert_eq!(rc, Z_OK);
            assert_eq!(rows_of(&out), Vec::new());
            assert!(wz_capi_c_internal_config_verdict_check(&out));
            drop_verdict(&mut out);

            assert_eq!(
                wz_capi_c_config_validate_topology(
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                    std::ptr::null(),
                    0,
                    std::ptr::null_mut(),
                ),
                Z_ENULL
            );
        }
    }

    /// The handle's own contract: an index past the end and a null verdict
    /// answer with the code or `false` and an EMPTY view, a second drop is a
    /// no-op, and the gravestone checks as absent.
    #[test]
    fn the_accessors_and_the_handle_keep_their_contracts() {
        // SAFETY: the fixtures and doors are this test's own.
        unsafe {
            let cfg = config_of(&[("scouting/multicast/enabled", "false")]);
            let mut out = null_verdict();
            assert_eq!(
                wz_capi_c_config_validate(z_config_loan(&cfg), &mut out),
                Z_OK
            );
            let loaned = wz_capi_c_config_verdict_loan(&out);
            let len = wz_capi_c_config_verdict_get_row_count(loaned);
            assert_eq!(len, 3);

            let mut view = empty_view();
            let mut n = 0usize;
            assert_eq!(
                wz_capi_c_config_verdict_get_row_variant(loaned, len, &mut view),
                Z_EINVAL
            );
            assert_eq!(text_of(&view), "");
            assert_eq!(
                wz_capi_c_config_verdict_get_row_message(loaned, len, &mut view),
                Z_EINVAL
            );
            assert_eq!(
                wz_capi_c_config_verdict_get_row_finding(loaned, len, &mut n),
                Z_EINVAL
            );
            assert!(!wz_capi_c_config_verdict_get_row_node(
                loaned, len, &mut view
            ));
            assert!(!wz_capi_c_config_verdict_get_row_key(
                loaned, len, &mut view
            ));
            assert!(!wz_capi_c_config_verdict_get_row_endpoint(
                loaned, len, &mut view
            ));
            assert_eq!(text_of(&view), "");

            // Null everywhere.
            let none = std::ptr::null();
            assert_eq!(wz_capi_c_config_verdict_get_row_count(none), 0);
            assert_eq!(wz_capi_c_config_verdict_get_finding_count(none), 0);
            assert_eq!(
                wz_capi_c_config_verdict_get_row_variant(none, 0, &mut view),
                Z_ENULL
            );
            assert_eq!(
                wz_capi_c_config_verdict_get_row_finding(none, 0, &mut n),
                Z_ENULL
            );
            assert!(!wz_capi_c_config_verdict_get_row_key(none, 0, &mut view));
            assert_eq!(
                wz_capi_c_config_verdict_get_row_variant(loaned, 0, std::ptr::null_mut()),
                Z_ENULL
            );

            // Drop is idempotent and leaves the gravestone.
            assert!(wz_capi_c_internal_config_verdict_check(&out));
            drop_verdict(&mut out);
            assert!(!wz_capi_c_internal_config_verdict_check(&out));
            drop_verdict(&mut out);
            wz_capi_c_config_verdict_drop(std::ptr::null_mut());
            wz_capi_c_internal_config_verdict_null(&mut out);
            assert!(!wz_capi_c_internal_config_verdict_check(&out));
        }
    }
}
