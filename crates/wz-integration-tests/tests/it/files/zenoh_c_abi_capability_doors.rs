// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The doors of each capability of the zenoh-c ABI's library, held to the
//! library a build makes with the capability and without it.
//!
//! `crates/wz-capi-c/include/wz_capi_c.h` declares every `wz_capi_c_*` door to
//! every program, whatever the library was built with: a program that calls a
//! door of a capability the library lacks fails to link, which the header states
//! as the report it is owed. So the off form of a capability here is a fact of
//! the library alone, the door's absence from its exports, and no compiler of a
//! C program finds a door that stayed in a build that should not carry it.
//!
//! Three corners, each read from another place:
//!
//! * the TABLE below: each capability that has doors, with the doors;
//! * the SOURCE: the feature a door's module, or the door itself, stands under
//!   in `crates/wz-capi-c/src`, and the register of the wz-own doors
//!   (`docs/abi/capi-c/register.toml`), which every `wz_capi_c_*` door of the
//!   table and of no capability make up together;
//! * the LIBRARY: the default build, which has no capability of the table and
//!   exports no door of one, and the lane's build with capabilities on, which
//!   exports every door of each it has and none of the others'.
//!
//! `scripts/lib/capi_c_abi_pin.py` holds the whole `wz_capi_c_*` set of the
//! lane's build to the register. It reads one build, with its capabilities on,
//! so it cannot say which capability a door belongs to, nor that a build without
//! one lacks it; those are this file's.
//!
//! A door a macro writes has its name where the macro is called, which the
//! reader of the source does not see. No capability of the table has one: a
//! `wz_capi_c_*` door written so would be in the lane's library and in neither
//! list here, and the register, which the pin holds that library to, would
//! differ from the two lists.
//!
//! The tests that read a library are ignored and carry a token Layer E's sweep
//! skips: the libraries are Layer C1cc's. The two that read the sources alone
//! run wherever the crate's tests do.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use wz_integration_tests::bounded::BoundedOutput as _;
use wz_integration_tests::common::{
    wz_capi_c_capabilities_on, wz_capi_c_cdylib, wz_capi_c_default_cdylib,
};

/// A capability of the zenoh-c ABI that has doors, and the functions the
/// library exports only when it is built with it.
struct Capability {
    name: &'static str,
    doors: &'static [&'static str],
}

/// Every capability whose doors the crate compiles only with it, zenoh-c's own
/// names among them (`advanced`). A door beside which the source names a second
/// feature (`interceptors`, `liveliness-get`) is listed under its capability:
/// both are in the crate's default.
const CAPABILITIES: &[Capability] = &[
    Capability {
        name: "advanced",
        doors: &[
            "wz_capi_c_declare_advanced_publisher",
            "ze_advanced_publisher_cache_options_default",
            "ze_advanced_publisher_declare_background_matching_listener",
            "ze_advanced_publisher_declare_matching_listener",
            "ze_advanced_publisher_delete",
            "ze_advanced_publisher_delete_options_default",
            "ze_advanced_publisher_drop",
            "ze_advanced_publisher_get_matching_status",
            "ze_advanced_publisher_id",
            "ze_advanced_publisher_keyexpr",
            "ze_advanced_publisher_loan",
            "ze_advanced_publisher_loan_mut",
            "ze_advanced_publisher_options_default",
            "ze_advanced_publisher_put",
            "ze_advanced_publisher_put_options_default",
            "ze_advanced_publisher_sample_miss_detection_options_default",
            "ze_advanced_subscriber_declare_background_sample_miss_listener",
            "ze_advanced_subscriber_declare_sample_miss_listener",
            "ze_advanced_subscriber_detect_publishers",
            "ze_advanced_subscriber_detect_publishers_background",
            "ze_advanced_subscriber_drop",
            "ze_advanced_subscriber_history_options_default",
            "ze_advanced_subscriber_id",
            "ze_advanced_subscriber_keyexpr",
            "ze_advanced_subscriber_last_sample_miss_detection_options_default",
            "ze_advanced_subscriber_loan",
            "ze_advanced_subscriber_options_default",
            "ze_advanced_subscriber_recovery_options_default",
            "ze_closure_miss",
            "ze_closure_miss_call",
            "ze_closure_miss_drop",
            "ze_closure_miss_loan",
            "ze_declare_advanced_publisher",
            "ze_declare_advanced_subscriber",
            "ze_declare_background_advanced_subscriber",
            "ze_internal_advanced_publisher_check",
            "ze_internal_advanced_publisher_null",
            "ze_internal_advanced_subscriber_check",
            "ze_internal_advanced_subscriber_null",
            "ze_internal_closure_miss_check",
            "ze_internal_closure_miss_null",
            "ze_internal_sample_miss_listener_check",
            "ze_internal_sample_miss_listener_null",
            "ze_sample_miss_listener_drop",
            "ze_undeclare_advanced_publisher",
            "ze_undeclare_advanced_subscriber",
            "ze_undeclare_sample_miss_listener",
        ],
    },
    Capability {
        name: "app-transport",
        doors: &[
            "wz_capi_c_config_set_transport",
            "wz_capi_c_internal_transport_check",
            "wz_capi_c_internal_transport_null",
            "wz_capi_c_transport_accepted",
            "wz_capi_c_transport_closed",
            "wz_capi_c_transport_drop",
            "wz_capi_c_transport_event",
            "wz_capi_c_transport_loan",
            "wz_capi_c_transport_move",
            "wz_capi_c_transport_new_in",
            "wz_capi_c_transport_received",
            "wz_capi_c_transport_storage_size",
        ],
    },
    Capability {
        name: "clock-source",
        doors: &[
            "wz_capi_c_clock_report",
            "wz_capi_c_clock_source_register",
            "wz_capi_c_clock_source_unregister",
        ],
    },
    Capability {
        name: "config-drive",
        doors: &["wz_capi_c_config_set_drive"],
    },
    Capability {
        name: "config-surface",
        doors: &[
            "wz_capi_c_config_get_disposition",
            "wz_capi_c_config_honoured",
            "wz_capi_c_config_honoured_count",
        ],
    },
    Capability {
        name: "config-verdict",
        doors: &[
            "wz_capi_c_config_get_acl_verdicts",
            "wz_capi_c_config_get_device_requires",
            "wz_capi_c_config_link_scheme",
            "wz_capi_c_config_link_scheme_count",
            "wz_capi_c_config_to_json5",
            "wz_capi_c_config_validate",
            "wz_capi_c_config_validate_for_build",
            "wz_capi_c_config_validate_topology",
            "wz_capi_c_config_verdict_drop",
            "wz_capi_c_config_verdict_get_finding_count",
            "wz_capi_c_config_verdict_get_row_count",
            "wz_capi_c_config_verdict_loan",
            "wz_capi_c_config_verdict_get_row_endpoint",
            "wz_capi_c_config_verdict_get_row_finding",
            "wz_capi_c_config_verdict_get_row_key",
            "wz_capi_c_config_verdict_get_row_message",
            "wz_capi_c_config_verdict_get_row_node",
            "wz_capi_c_config_verdict_get_row_variant",
            "wz_capi_c_config_zenoh_link_scheme",
            "wz_capi_c_config_zenoh_link_scheme_count",
            "wz_capi_c_internal_config_verdict_check",
            "wz_capi_c_internal_config_verdict_null",
        ],
    },
    Capability {
        name: "e2e-sender",
        doors: &[
            "wz_capi_c_e2e_sender_drop",
            "wz_capi_c_e2e_sender_loan",
            "wz_capi_c_e2e_sender_new",
            "wz_capi_c_e2e_sender_get_next_counter",
            "wz_capi_c_e2e_sender_set_next",
            "wz_capi_c_e2e_sender_protect",
            "wz_capi_c_internal_e2e_sender_check",
            "wz_capi_c_internal_e2e_sender_null",
        ],
    },
    Capability {
        name: "event-ring",
        doors: &[
            "wz_capi_c_event_get_dropped",
            "wz_capi_c_event_emit",
            "wz_capi_c_event_read",
            "wz_capi_c_event_advance",
        ],
    },
    Capability {
        name: "group",
        doors: &[
            "wz_capi_c_closure_group_event",
            "wz_capi_c_closure_group_event_call",
            "wz_capi_c_closure_group_event_drop",
            "wz_capi_c_closure_group_event_loan",
            "wz_capi_c_closure_member",
            "wz_capi_c_closure_member_call",
            "wz_capi_c_closure_member_drop",
            "wz_capi_c_closure_member_loan",
            "wz_capi_c_group_drop",
            "wz_capi_c_group_event_get_kind",
            "wz_capi_c_group_event_get_member",
            "wz_capi_c_group_event_get_member_id",
            "wz_capi_c_group_get_id",
            "wz_capi_c_group_join",
            "wz_capi_c_group_get_leader",
            "wz_capi_c_group_loan",
            "wz_capi_c_group_get_local_member_id",
            "wz_capi_c_group_get_size",
            "wz_capi_c_group_subscribe",
            "wz_capi_c_group_get_view",
            "wz_capi_c_group_wait_for_view_size",
            "wz_capi_c_internal_closure_group_event_check",
            "wz_capi_c_internal_closure_group_event_null",
            "wz_capi_c_internal_closure_member_check",
            "wz_capi_c_internal_closure_member_null",
            "wz_capi_c_internal_group_check",
            "wz_capi_c_internal_group_null",
            "wz_capi_c_internal_member_check",
            "wz_capi_c_internal_member_null",
            "wz_capi_c_member_clone",
            "wz_capi_c_member_drop",
            "wz_capi_c_member_get_id",
            "wz_capi_c_member_get_info",
            "wz_capi_c_member_get_lease_ms",
            "wz_capi_c_member_get_liveliness",
            "wz_capi_c_member_loan",
            "wz_capi_c_member_new",
            "wz_capi_c_member_options_default",
            "wz_capi_c_member_refresh_ratio",
        ],
    },
    Capability {
        name: "identity-make",
        doors: &["wz_capi_c_identity_make"],
    },
    Capability {
        name: "layout-doors",
        doors: &["wz_capi_c_layout", "wz_capi_c_layout_name"],
    },
    Capability {
        name: "lifecycle-doors",
        doors: &["wz_capi_c_lifecycle_key", "wz_capi_c_lifecycle_read"],
    },
    Capability {
        name: "resource-snapshot",
        doors: &[
            "wz_capi_c_snapshot_poll",
            "wz_capi_c_snapshot_read",
            "wz_capi_c_snapshot_set_source",
            "wz_capi_c_snapshot_get_size",
        ],
    },
    Capability {
        name: "rx-callback-offload",
        doors: &[
            "wz_capi_c_declare_subscriber_offloaded",
            "wz_capi_c_offload_options_default",
            "wz_capi_c_subscriber_get_offload_counts",
        ],
    },
    Capability {
        name: "segment-sender",
        doors: &[
            "wz_capi_c_internal_segment_sender_check",
            "wz_capi_c_internal_segment_sender_null",
            "wz_capi_c_segment_put_options_default",
            "wz_capi_c_segment_sender_drop",
            "wz_capi_c_segment_sender_loan",
            "wz_capi_c_segment_sender_new",
            "wz_capi_c_segment_sender_get_next_number",
            "wz_capi_c_segment_sender_put",
            "wz_capi_c_segment_sender_set_next",
            "wz_capi_c_segment_sender_split",
        ],
    },
    Capability {
        name: "session-step",
        doors: &["wz_capi_c_session_step"],
    },
    Capability {
        name: "supervision",
        doors: &[
            "wz_capi_c_supervision_check",
            "wz_capi_c_supervision_feed",
            "wz_capi_c_supervision_get_healthy",
            "wz_capi_c_supervision_set_callback",
            "wz_capi_c_supervision_start",
            "wz_capi_c_supervision_get_state",
            "wz_capi_c_supervision_stop",
        ],
    },
    Capability {
        name: "switch-doors",
        doors: &[
            "wz_capi_c_declare_publisher",
            "wz_capi_c_declare_querier",
            "wz_capi_c_declare_queryable",
            "wz_capi_c_declare_subscriber",
            "wz_capi_c_delete",
            "wz_capi_c_entity_options_default",
            "wz_capi_c_get",
            "wz_capi_c_liveliness_declare_subscriber",
            "wz_capi_c_liveliness_declare_token",
            "wz_capi_c_liveliness_get",
            "wz_capi_c_publish_options_default",
            "wz_capi_c_put",
            "wz_capi_c_query_options_default",
        ],
    },
    Capability {
        name: "time-base",
        doors: &[
            "wz_capi_c_config_set_time_base",
            "wz_capi_c_internal_time_base_check",
            "wz_capi_c_internal_time_base_null",
            "wz_capi_c_time_base_advanced",
            "wz_capi_c_time_base_drop",
            "wz_capi_c_time_base_loan",
            "wz_capi_c_time_base_move",
            "wz_capi_c_time_base_new_in",
            "wz_capi_c_time_base_storage_size",
        ],
    },
    Capability {
        name: "transfer-endpoint",
        doors: &[
            "wz_capi_c_internal_transfer_endpoint_check",
            "wz_capi_c_internal_transfer_endpoint_null",
            "wz_capi_c_transfer_binding_options_default",
            "wz_capi_c_transfer_endpoint_admit",
            "wz_capi_c_transfer_endpoint_bind",
            "wz_capi_c_transfer_endpoint_cancel",
            "wz_capi_c_transfer_endpoint_cancel_received",
            "wz_capi_c_transfer_endpoint_drive",
            "wz_capi_c_transfer_endpoint_drop",
            "wz_capi_c_transfer_endpoint_find_channel",
            "wz_capi_c_transfer_endpoint_get_counts",
            "wz_capi_c_transfer_endpoint_get_next_due",
            "wz_capi_c_transfer_endpoint_give_back",
            "wz_capi_c_transfer_endpoint_judge",
            "wz_capi_c_transfer_endpoint_loan",
            "wz_capi_c_transfer_endpoint_move",
            "wz_capi_c_transfer_endpoint_new_in",
            "wz_capi_c_transfer_endpoint_next_event",
            "wz_capi_c_transfer_endpoint_next_put",
            "wz_capi_c_transfer_endpoint_node_gone",
            "wz_capi_c_transfer_endpoint_options_default",
            "wz_capi_c_transfer_endpoint_poll",
            "wz_capi_c_transfer_endpoint_receive",
            "wz_capi_c_transfer_endpoint_send",
            "wz_capi_c_transfer_endpoint_settle",
            "wz_capi_c_transfer_endpoint_storage_size",
            "wz_capi_c_transfer_send_options_default",
        ],
    },
];

/// The `wz_capi_c_*` doors no capability of the table carries: every build
/// exports them.
const DOORS_OF_NO_CAPABILITY: &[&str] = &[
    "wz_capi_c_abi_version",
    "wz_capi_c_conformance_digest",
    "wz_capi_c_session_get_max_message_bytes",
];

/// The prefix of the library's wz-own doors.
const WZ_DOOR: &str = "wz_capi_c_";

fn doors_of(capability: &str) -> &'static [&'static str] {
    CAPABILITIES
        .iter()
        .find(|row| row.name == capability)
        .unwrap_or_else(|| panic!("`{capability}` is no capability of the table"))
        .doors
}

/// The names `library` defines in its dynamic symbol table.
fn exported_names(library: &Path) -> BTreeSet<String> {
    let out = Command::new("nm")
        .arg("-D")
        .arg("--defined-only")
        .arg(library)
        .output_bounded()
        .unwrap_or_else(|e| panic!("nm reads {}: {e}", library.display()));
    assert!(
        out.status.success(),
        "nm failed on {}: {}",
        library.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    let names: BTreeSet<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().nth(2))
        .map(|name| name.split('@').next().unwrap_or(name).to_owned())
        .collect();
    assert!(
        names.contains("z_open") && names.contains("wz_capi_c_abi_version"),
        "CONTROL: {} exports neither `z_open` nor `wz_capi_c_abi_version`, which every \
         build of the library exports: the read found {} name(s), and a short read \
         would call a door absent",
        library.display(),
        names.len()
    );
    names
}

/// The features a `cfg` attribute's text needs on and needs off: each
/// `feature = "<name>"` of it, off when it stands under an odd number of `not`.
fn cfg_features(cfg: &str, on: &mut BTreeSet<String>, off: &mut BTreeSet<String>) {
    let mut operators: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut key = String::new();
    let mut chars = cfg.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_ascii_alphanumeric() || c == '_' => word.push(c),
            '(' => operators.push(std::mem::take(&mut word)),
            ')' => {
                operators.pop();
                word.clear();
            }
            '=' => key = std::mem::take(&mut word),
            '"' => {
                let value: String = chars.by_ref().take_while(|&c| c != '"').collect();
                if key == "feature" {
                    let negated = operators
                        .iter()
                        .filter(|op| op.as_str() == "not")
                        .fold(false, |negated, _| !negated);
                    if negated {
                        off.insert(value);
                    } else {
                        on.insert(value);
                    }
                }
                key.clear();
                word.clear();
            }
            ' ' => {}
            _ => word.clear(),
        }
    }
}

/// The attributes that stand over the item at `lines[at]`, nearest first: the
/// attribute and comment lines directly above it, an attribute that spans
/// lines joined from its head to its tail.
fn attributes_over(lines: &[&str], at: usize) -> Vec<String> {
    let mut attributes = Vec::new();
    let mut above = at;
    while above > 0 {
        let line = lines[above - 1].trim();
        if line.starts_with("//") {
            above -= 1;
        } else if line.starts_with("#[") && line.ends_with(']') {
            attributes.push(line.to_owned());
            above -= 1;
        } else if line.ends_with(")]") {
            let mut text = String::new();
            loop {
                assert!(above > 0, "an attribute's tail with no head above it");
                above -= 1;
                let part = lines[above].trim();
                text.insert_str(0, part);
                if part.starts_with("#[") {
                    break;
                }
            }
            attributes.push(text);
        } else {
            break;
        }
    }
    attributes
}

/// The `cfg` attributes among [`attributes_over`].
fn cfgs_over(lines: &[&str], at: usize) -> Vec<String> {
    attributes_over(lines, at)
        .into_iter()
        .filter(|attribute| attribute.starts_with("#[cfg("))
        .collect()
}

/// Whether the item at `lines[at]` is exported under its own name.
fn is_exported(lines: &[&str], at: usize) -> bool {
    attributes_over(lines, at)
        .iter()
        .any(|attribute| attribute.contains("no_mangle"))
}

/// The name of the C function `line` opens the definition of, if it opens one.
fn extern_fn_name(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let rest = line
        .strip_prefix("pub unsafe extern \"C\" fn ")
        .or_else(|| line.strip_prefix("pub extern \"C\" fn "))?;
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
    // A macro's template names its function by a parameter, and has no name here.
    if end == 0 {
        return None;
    }
    Some(&rest[..end])
}

fn rust_files(dir: &Path, into: &mut Vec<std::path::PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            rust_files(&path, into);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            into.push(path);
        }
    }
}

/// Every exported C function of `crates/wz-capi-c/src`, with the features its
/// definition needs on: those of its own `cfg` attributes and of the ones over
/// the declaration, in `lib.rs`, of the module its file belongs to. A module
/// declared further down is read with no feature of its own, so a door that
/// only such a declaration puts under a capability reads as under none, and
/// the table, which says otherwise, fails. For the same reason an exported
/// function that is not at the top of its file is refused: what encloses it
/// could put it under a feature this does not read.
fn exported_functions() -> BTreeMap<String, BTreeSet<String>> {
    let src = wz_codegen_build::data_dir("crates/wz-capi-c/src");
    let lib = std::fs::read_to_string(src.join("lib.rs")).expect("read lib.rs");
    let lib_lines: Vec<&str> = lib.lines().collect();
    let mut modules: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (at, line) in lib_lines.iter().enumerate() {
        let declared = ["pub mod ", "pub(crate) mod ", "mod "]
            .iter()
            .find_map(|head| line.strip_prefix(head))
            .and_then(|rest| rest.strip_suffix(';'));
        if let Some(name) = declared {
            modules.insert(name, cfgs_over(&lib_lines, at));
        }
    }
    assert!(
        modules.len() > 20,
        "lib.rs declares {} module(s) the reader saw: it stopped reading declarations",
        modules.len()
    );

    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut functions = BTreeMap::new();
    for path in files {
        let relative = path.strip_prefix(&src).expect("a file of src");
        let first = relative
            .components()
            .next()
            .expect("a path of one part at least")
            .as_os_str()
            .to_string_lossy()
            .into_owned();
        let module = first.strip_suffix(".rs").unwrap_or(&first);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let lines: Vec<&str> = text.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            let Some(name) = extern_fn_name(line) else {
                continue;
            };
            if !is_exported(&lines, at) {
                continue;
            }
            assert!(
                !line.starts_with(char::is_whitespace),
                "{}:{}: `{name}` is exported from inside another item, whose `cfg` this \
                 reader does not see: define the door at the top of its file",
                path.display(),
                at + 1
            );
            let mut on = BTreeSet::new();
            let mut off = BTreeSet::new();
            let over_module = modules.get(module).cloned().unwrap_or_default();
            for cfg in cfgs_over(&lines, at).iter().chain(&over_module) {
                cfg_features(cfg, &mut on, &mut off);
            }
            functions.insert(name.to_owned(), on);
        }
    }
    assert!(
        functions.len() > 500,
        "{} exported function(s) read from the crate: the reader stopped seeing \
         `#[no_mangle]`, and every capability would read as having no door",
        functions.len()
    );
    functions
}

/// The `wz_capi_c_*` doors the library's own ABI has: those its register numbers and holds
/// for not retired, and those the pending records of its family add, less those they retire,
/// which the landing numbers into it (`scripts/lib/abi_register.py`, the catalog of its
/// check 4).
fn registered_doors() -> BTreeSet<String> {
    let path = wz_codegen_build::data("docs/abi/capi-c/register.toml");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let mut doors = doors_of_a_register(&text);
    let (added, retired) = pending_doors();
    doors.extend(added);
    let unnumbered: Vec<&String> = retired.difference(&doors).collect();
    assert!(
        unnumbered.is_empty(),
        "a pending record retires a door the register does not number: {unnumbered:?}"
    );
    doors.retain(|door| !retired.contains(door));
    assert!(
        doors.len() > 100 && doors.iter().all(|door| door.starts_with(WZ_DOOR)),
        "{}: {} symbol row(s) read, not the register of the `{WZ_DOOR}*` doors",
        path.display(),
        doors.len()
    );
    doors
}

/// The doors a register's text numbers: each of its `[[symbol]]` rows that states no revision
/// it was retired in.
fn doors_of_a_register(text: &str) -> BTreeSet<String> {
    text.split("\n[[symbol]]\n")
        .skip(1)
        .map(|row| row.split("\n[[").next().unwrap_or(row))
        .filter(|row| !row.lines().any(|line| line.starts_with("retired = ")))
        .filter_map(|row| row.lines().find_map(|line| line.strip_prefix("name = \"")))
        .filter_map(|rest| rest.strip_suffix('"'))
        .map(str::to_owned)
        .collect()
}

/// The doors the pending records of the family add, and those they retire
/// (`docs/abi/pending`, [`doors_a_record_lists`]). A tree with no pending record has none of
/// either and holds no `pending` directory, so the declaration names the register's root.
fn pending_doors() -> (BTreeSet<String>, BTreeSet<String>) {
    let dir = wz_codegen_build::data_dir("docs/abi").join("pending");
    let (mut added, mut retired) = (BTreeSet::new(), BTreeSet::new());
    let Ok(records) = std::fs::read_dir(&dir) else {
        return (added, retired);
    };
    for record in records {
        let path = record
            .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
            .path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        added.extend(doors_a_record_lists(&text, "adds"));
        retired.extend(doors_a_record_lists(&text, "retires"));
    }
    (added, retired)
}

/// The doors a pending record lists under `key`: each entry of the list, on one line
/// or over several, that names a door, in a record of `family = "capi-c"`.
fn doors_a_record_lists(record: &str, key: &str) -> BTreeSet<String> {
    let of_the_family = record
        .lines()
        .any(|line| line.trim() == "family = \"capi-c\"");
    let Some((_, list)) = record.split_once(&format!("\n{key} = [")) else {
        return BTreeSet::new();
    };
    if !of_the_family {
        return BTreeSet::new();
    }
    let entries = list.split_once(']').map_or(list, |(entries, _)| entries);
    entries
        .split(',')
        .map(|entry| entry.trim().trim_matches('"'))
        .filter(|name| name.starts_with(WZ_DOOR))
        .map(str::to_owned)
        .collect()
}

/// A record's doors are read whether its list stands on one line or over several, and a record
/// of another family, or with no list, adds none.
#[test]
fn a_pending_record_s_doors_are_read_from_a_list_of_either_shape() {
    let doors = |record: &str| {
        doors_a_record_lists(record, "adds")
            .into_iter()
            .collect::<Vec<_>>()
    };
    let family = "change = \"addition\"\nfamily = \"capi-c\"\n";
    assert_eq!(
        doors(&format!(
            "{family}adds = [\"wz_capi_c_a\", \"wz_capi_c_b\"]\nrelease = true\n"
        )),
        ["wz_capi_c_a", "wz_capi_c_b"]
    );
    assert_eq!(
        doors(&format!(
            "{family}adds = [\n    \"wz_capi_c_a\",\n    \"wz_capi_c_b\",\n]\n"
        )),
        ["wz_capi_c_a", "wz_capi_c_b"]
    );
    assert!(doors(family).is_empty());
    assert!(doors("change = \"addition\"\nadds = [\"wz_capi_c_a\"]\n").is_empty());

    let both =
        format!("{family}retires = [\"wz_capi_c_old\"]\nadds = [\n    \"wz_capi_c_a\",\n]\n");
    assert_eq!(doors(&both), ["wz_capi_c_a"], "a retired door is not added");
    assert!(doors_a_record_lists(&both, "retires")
        .into_iter()
        .eq(["wz_capi_c_old"]));
}

/// A register's retired row names no door of the library, and the row after it does.
#[test]
fn a_retired_row_of_the_register_is_no_door() {
    let register = "released_majors = [1]\n\n[[revision]]\nrevision = 2\nsummary = '''\n\
         name = \"wz_capi_c_told\"\n'''\n\n[[symbol]]\nname = \"wz_capi_c_old\"\nsince = 1\n\
         retired = 2\n\n[[symbol]]\nname = \"wz_capi_c_new\"\nsince = 2\n";
    assert!(doors_of_a_register(register)
        .into_iter()
        .eq(["wz_capi_c_new"]));
}

/// The reader's own control: what it makes of the shapes a `cfg` takes in the
/// crate, so that a capability read off a door is the one the source states.
#[test]
fn the_wz_capi_c_door_reader_tells_a_feature_needed_on_from_one_needed_off() {
    let read = |cfg: &str| {
        let (mut on, mut off) = (BTreeSet::new(), BTreeSet::new());
        cfg_features(cfg, &mut on, &mut off);
        (
            on.into_iter().collect::<Vec<_>>().join(","),
            off.into_iter().collect::<Vec<_>>().join(","),
        )
    };
    assert_eq!(
        read("#[cfg(feature = \"group\")]"),
        ("group".to_owned(), String::new())
    );
    assert_eq!(
        read("#[cfg(all(feature = \"group\", not(feature = \"zenoh-c-no-unstable-api\")))]"),
        ("group".to_owned(), "zenoh-c-no-unstable-api".to_owned())
    );
    assert_eq!(
        read("#[cfg(all(feature = \"config-verdict\", feature = \"interceptors\"))]"),
        ("config-verdict,interceptors".to_owned(), String::new())
    );
    assert_eq!(
        read("#[cfg(not(any(feature = \"a\", not(feature = \"b\"))))]"),
        ("b".to_owned(), "a".to_owned())
    );
    assert_eq!(
        read("#[cfg(all(unix, target_os = \"linux\"))]"),
        (String::new(), String::new())
    );

    let lines = [
        "#[cfg(feature = \"a\")]",
        "/// A door.",
        "#[cfg(all(",
        "    feature = \"b\",",
        "    not(feature = \"c\")",
        "))]",
        "#[no_mangle]",
        "pub unsafe extern \"C\" fn wz_capi_c_sample(x: u8) -> u8 {",
        "pub fn not_a_door() {}",
    ];
    assert_eq!(extern_fn_name(lines[7]), Some("wz_capi_c_sample"));
    assert_eq!(extern_fn_name(lines[8]), None);
    assert_eq!(
        extern_fn_name("        pub unsafe extern \"C\" fn $drop(this_: *mut $Moved) {"),
        None
    );
    assert!(is_exported(&lines, 7));
    assert!(!is_exported(&lines, 5));
    assert_eq!(
        cfgs_over(&lines, 7),
        vec![
            "#[cfg(all(feature = \"b\",not(feature = \"c\")))]".to_owned(),
            "#[cfg(feature = \"a\")]".to_owned(),
        ]
    );
}

/// THE TABLE AGAINST THE SOURCE AND THE REGISTER.
///
/// A capability's doors are the exported functions the source puts under its
/// feature, no more and no fewer; no door stands under two capabilities; and
/// every `wz_capi_c_*` door is one of a capability or one of none, which
/// together are the register's symbols. So a door that moves under another
/// feature, a door added under one, and a door added under none each change
/// this file in the commit that makes them.
#[test]
fn every_wz_capi_c_door_stands_under_the_capability_the_table_names() {
    let functions = exported_functions();
    let capabilities: BTreeSet<&str> = CAPABILITIES.iter().map(|row| row.name).collect();
    assert_eq!(
        capabilities.len(),
        CAPABILITIES.len(),
        "a capability has two rows of the table"
    );

    let mut tabled: BTreeMap<&str, &str> = BTreeMap::new();
    for row in CAPABILITIES {
        for &door in row.doors {
            if let Some(other) = tabled.insert(door, row.name) {
                panic!(
                    "`{door}` is a door of `{other}` and of `{}` in the table",
                    row.name
                );
            }
        }
        let stated: BTreeSet<&str> = row.doors.iter().copied().collect();
        let in_source: BTreeSet<&str> = functions
            .iter()
            .filter(|(_, on)| on.contains(row.name))
            .map(|(name, _)| name.as_str())
            .collect();
        assert!(
            !in_source.is_empty(),
            "CONTROL: the source puts no exported function under `{}`: the reader \
             lost the feature, or the capability has no door any more",
            row.name
        );
        let unlisted: Vec<&str> = in_source.difference(&stated).copied().collect();
        let gone: Vec<&str> = stated.difference(&in_source).copied().collect();
        assert!(
            unlisted.is_empty() && gone.is_empty(),
            "the doors of `{}` in the table are not those the source puts under the \
             feature.\n  under the feature and not in the table: {unlisted:?}\n  in the \
             table and not under the feature: {gone:?}",
            row.name
        );
    }
    for (name, on) in &functions {
        let under: Vec<&str> = on
            .iter()
            .map(String::as_str)
            .filter(|feature| capabilities.contains(feature))
            .collect();
        assert!(
            under.len() <= 1,
            "`{name}` stands under {under:?}, two capabilities of the table: the build \
             that has it is neither's alone"
        );
    }

    let of_none: BTreeSet<&str> = DOORS_OF_NO_CAPABILITY.iter().copied().collect();
    let wz_in_source: BTreeSet<&str> = functions
        .keys()
        .map(String::as_str)
        .filter(|name| name.starts_with(WZ_DOOR))
        .collect();
    let wz_in_table: BTreeSet<&str> = tabled
        .keys()
        .copied()
        .filter(|door| door.starts_with(WZ_DOOR))
        .chain(of_none.iter().copied())
        .collect();
    let unnamed: Vec<&str> = wz_in_source.difference(&wz_in_table).copied().collect();
    let unwritten: Vec<&str> = wz_in_table.difference(&wz_in_source).copied().collect();
    assert!(
        unnamed.is_empty() && unwritten.is_empty(),
        "the `{WZ_DOOR}*` doors the source exports are not those of the table's \
         capabilities and of no capability together.\n  exported and in neither list \
         (name it under its capability, or under none): {unnamed:?}\n  listed and not \
         exported: {unwritten:?}"
    );
    for door in &of_none {
        assert!(
            !tabled.contains_key(door),
            "`{door}` is a door of `{}` and of no capability at once",
            tabled[door]
        );
    }
    let registered = registered_doors();
    let registered: BTreeSet<&str> = registered.iter().map(String::as_str).collect();
    let unregistered: Vec<&str> = wz_in_table.difference(&registered).copied().collect();
    let unlisted: Vec<&str> = registered.difference(&wz_in_table).copied().collect();
    assert!(
        unregistered.is_empty() && unlisted.is_empty(),
        "the `{WZ_DOOR}*` doors of the table and of no capability are not the \
         register's symbols (docs/abi/capi-c/register.toml).\n  listed here and not \
         registered: {unregistered:?}\n  registered and not listed here: {unlisted:?}"
    );
}

/// The exports of the default library, read once for the tests below.
fn default_exports() -> &'static BTreeSet<String> {
    static EXPORTS: OnceLock<BTreeSet<String>> = OnceLock::new();
    EXPORTS.get_or_init(|| exported_names(&wz_capi_c_default_cdylib()))
}

/// THE OFF FORM of one capability: the library of the crate's default, which
/// is zenoh-c's own default build and has no capability of the table
/// (`scripts/lib/wz_config.py`, `default_build_findings`), exports none of the
/// capability's doors. A door compiled in though its capability is off, a
/// `#[no_mangle]` left outside its `cfg` or a feature another one turns on
/// unasked, is what this names, with the capability it belongs to.
fn the_default_library_exports_none_of(capability: &str) {
    let exported = default_exports();
    let present: Vec<&str> = doors_of(capability)
        .iter()
        .copied()
        .filter(|door| exported.contains(*door))
        .collect();
    assert!(
        present.is_empty(),
        "the library built without `{capability}` exports {} of its {} door(s):\n{}",
        present.len(),
        doors_of(capability).len(),
        present.join("\n")
    );
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_advanced_exports_none_of_its_doors() {
    the_default_library_exports_none_of("advanced");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_app_transport_exports_none_of_its_doors() {
    the_default_library_exports_none_of("app-transport");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_clock_source_exports_none_of_its_doors() {
    the_default_library_exports_none_of("clock-source");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_config_drive_exports_none_of_its_doors() {
    the_default_library_exports_none_of("config-drive");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_config_surface_exports_none_of_its_doors() {
    the_default_library_exports_none_of("config-surface");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_config_verdict_exports_none_of_its_doors() {
    the_default_library_exports_none_of("config-verdict");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_e2e_sender_exports_none_of_its_doors() {
    the_default_library_exports_none_of("e2e-sender");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_event_ring_exports_none_of_its_doors() {
    the_default_library_exports_none_of("event-ring");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_group_exports_none_of_its_doors() {
    the_default_library_exports_none_of("group");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_identity_make_exports_none_of_its_doors() {
    the_default_library_exports_none_of("identity-make");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_layout_doors_exports_none_of_its_doors() {
    the_default_library_exports_none_of("layout-doors");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_lifecycle_doors_exports_none_of_its_doors() {
    the_default_library_exports_none_of("lifecycle-doors");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_resource_snapshot_exports_none_of_its_doors() {
    the_default_library_exports_none_of("resource-snapshot");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_rx_callback_offload_exports_none_of_its_doors() {
    the_default_library_exports_none_of("rx-callback-offload");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_segment_sender_exports_none_of_its_doors() {
    the_default_library_exports_none_of("segment-sender");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_session_step_exports_none_of_its_doors() {
    the_default_library_exports_none_of("session-step");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_supervision_exports_none_of_its_doors() {
    the_default_library_exports_none_of("supervision");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_switch_doors_exports_none_of_its_doors() {
    the_default_library_exports_none_of("switch-doors");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_time_base_exports_none_of_its_doors() {
    the_default_library_exports_none_of("time-base");
}

#[test]
#[ignore = "reads wz's default-form libwz_capi_c.so; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_without_transfer_endpoint_exports_none_of_its_doors() {
    the_default_library_exports_none_of("transfer-endpoint");
}

/// THE ON FORM, and the control of the reading above: the lane's library,
/// built with the capabilities its build records over the crate's default,
/// exports every door of each of them and no door of a capability it was not
/// built with.
///
/// A reader that saw no door anywhere would pass every test of the off form;
/// here the same reader must find each door of a capability that is on. The
/// two features the source names beside a capability on three doors are in the
/// crate's default, which this library is built over.
#[test]
#[ignore = "reads wz's libwz_capi_c.so built with capabilities on; run by run-ci Layer C1cc"]
fn a_wz_capi_c_library_exports_the_doors_of_the_capabilities_it_was_built_with() {
    let stated = wz_capi_c_capabilities_on();
    let on: BTreeSet<&str> = stated
        .split(',')
        .map(str::trim)
        .filter(|feature| !feature.is_empty())
        .collect();
    let exported = exported_names(&wz_capi_c_cdylib());
    let mut held = 0usize;
    for row in CAPABILITIES {
        let present: Vec<&str> = row
            .doors
            .iter()
            .copied()
            .filter(|door| exported.contains(*door))
            .collect();
        if on.contains(row.name) {
            let absent: Vec<&str> = row
                .doors
                .iter()
                .copied()
                .filter(|door| !exported.contains(*door))
                .collect();
            assert!(
                absent.is_empty(),
                "the library built with `{}` lacks {} of its {} door(s):\n{}",
                row.name,
                absent.len(),
                row.doors.len(),
                absent.join("\n")
            );
            held += 1;
        } else {
            assert!(
                present.is_empty(),
                "the library, built with {stated}, exports {} door(s) of `{}`, which \
                 it was not built with:\n{}",
                present.len(),
                row.name,
                present.join("\n")
            );
        }
    }
    assert!(
        held > 0,
        "the library's features name no capability that has doors ({stated}): the on form \
         was read of nothing"
    );
}
