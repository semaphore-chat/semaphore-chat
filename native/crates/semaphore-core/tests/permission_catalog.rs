//! The permission list the native apps show is the server's `RbacAction` enum, and Android's copy
//! of its words is up to date. `SEMAPHORE_WRITE_PERMISSIONS=1` rewrites that copy.

use semaphore_core::model::{PERMISSION_GROUP_LABELS, PERMISSIONS};
use semaphore_wire::enums::RbacAction;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

/// The enum of the pinned contract, which `semaphore-wire`'s `RbacAction` is generated from.
fn server_actions() -> BTreeSet<String> {
    let contract: serde_json::Value =
        serde_json::from_str(include_str!("../../../contract/openapi.json")).unwrap();
    contract["components"]["schemas"]["RbacAction"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_list_is_the_servers_enum() {
    let listed: BTreeSet<String> = PERMISSIONS.iter().map(|p| p.action.to_owned()).collect();
    assert_eq!(listed.len(), PERMISSIONS.len(), "an action is listed twice");
    let server = server_actions();
    assert_eq!(
        listed.difference(&server).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "listed, but the server doesn't have them"
    );
    assert_eq!(
        server.difference(&listed).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "the server has them, but they aren't listed"
    );
    for action in &listed {
        let wire: RbacAction = serde_json::from_value(action.clone().into()).unwrap();
        assert!(!matches!(wire, RbacAction::Unknown(_)), "{action}");
    }
}

#[test]
fn every_group_has_a_heading_and_an_action() {
    let headed: BTreeSet<&str> = PERMISSION_GROUP_LABELS.iter().map(|(id, _)| *id).collect();
    let used: BTreeSet<&str> = PERMISSIONS.iter().filter_map(|p| p.group).collect();
    assert_eq!(headed, used);
}

fn kotlin_map(name: &str, pairs: impl Iterator<Item = (&'static str, &'static str)>) -> String {
    let mut out = format!("\ninternal val {name}: Map<String, String> = mapOf(\n");
    for (key, value) in pairs {
        writeln!(out, "    {key:?} to {value:?},").unwrap();
    }
    out + ")\n"
}

#[test]
fn androids_copy_is_up_to_date() {
    let expected = format!(
        "// Generated from semaphore-core's permission_catalog.rs. Don't edit: change that list, then run\n\
         // `SEMAPHORE_WRITE_PERMISSIONS=1 cargo test -p semaphore-core --test permission_catalog`.\n\
         package app.semaphorechat.android.screens\n{}{}{}",
        kotlin_map(
            "PERMISSION_GROUP_LABELS",
            PERMISSION_GROUP_LABELS.iter().copied()
        ),
        kotlin_map(
            "PERMISSION_LABELS",
            PERMISSIONS.iter().map(|p| (p.action, p.label))
        ),
        kotlin_map(
            "PERMISSION_DESCRIPTIONS",
            PERMISSIONS.iter().map(|p| (p.action, p.description)),
        ),
    );
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../android/screens/src/main/java/app/semaphorechat/android/screens/PermissionText.kt",
    );
    if std::env::var_os("SEMAPHORE_WRITE_PERMISSIONS").is_some() {
        std::fs::write(&path, &expected).unwrap();
    }
    let actual = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(actual == expected, "PermissionText.kt is out of date");
}
