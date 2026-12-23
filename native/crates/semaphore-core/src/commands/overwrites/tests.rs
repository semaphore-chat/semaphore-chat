//! The rules against the fixtures the web and the server share
//! (`shared/src/permissions/__fixtures__/overwrites.json`), and what only the core's draft does.

use super::*;
use serde_json::{Value, json};

const FIXTURES: &str =
    include_str!("../../../../../../shared/src/permissions/__fixtures__/overwrites.json");

fn cases(group: &str) -> Vec<(String, Value, Value)> {
    let all: Value = serde_json::from_str(FIXTURES).unwrap();
    let cases = all[group].as_array().expect("a fixture group");
    assert!(!cases.is_empty());
    cases
        .iter()
        .map(|case| {
            (
                format!("{group}: {}", case["name"].as_str().unwrap()),
                case["input"].clone(),
                case["expected"].clone(),
            )
        })
        .collect()
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

fn row(value: &Value) -> OverwriteRow {
    OverwriteRow {
        target: match value["roleId"].as_str() {
            Some(id) => OverwriteTarget::Role {
                role_id: id.to_owned(),
                name: String::new(),
            },
            None => OverwriteTarget::Everyone,
        },
        allow: strings(&value["allow"]),
        deny: strings(&value["deny"]),
        role_missing: false,
    }
}

fn rows(value: &Value) -> Vec<OverwriteRow> {
    value.as_array().into_iter().flatten().map(row).collect()
}

fn out(rows: &[OverwriteRow]) -> Value {
    rows.iter()
        .map(|row| {
            json!({
                "targetType": if target_of(row).is_some() { "ROLE" } else { "EVERYONE" },
                "roleId": target_of(row),
                "allow": row.allow,
                "deny": row.deny,
            })
        })
        .collect()
}

/// `expected` in the same shape as `out`: the fixtures leave `roleId` off @everyone at times.
fn expected_rows(value: &Value) -> Value {
    out(&rows(value))
}

fn role(value: &Value) -> Role {
    Role {
        id: value["roleId"]
            .as_str()
            .or(value["id"].as_str())
            .unwrap()
            .to_owned(),
        name: value["name"].as_str().unwrap_or_default().to_owned(),
        position: value["position"].as_i64().unwrap_or_default(),
        actions: strings(&value["actions"]),
    }
}

fn roles(value: &Value) -> Vec<Role> {
    value.as_array().unwrap().iter().map(role).collect()
}

fn actor(value: &Value) -> Actor {
    Actor {
        held: value["actions"]
            .is_array()
            .then(|| strings(&value["actions"]).into_iter().collect()),
        best: value["bestPosition"].as_i64(),
        role_ids: BTreeSet::new(),
    }
}

fn state(value: &Value) -> OverrideState {
    match value.as_str().unwrap() {
        "allow" => OverrideState::Allow,
        "deny" => OverrideState::Deny,
        "inherit" => OverrideState::Inherit,
        other => panic!("state {other}"),
    }
}

fn preset(value: &Value) -> ChannelPreset {
    match value.as_str().unwrap() {
        "NORMAL" => ChannelPreset::Normal,
        "READ_ONLY" => ChannelPreset::ReadOnly,
        "ANNOUNCEMENT" => ChannelPreset::Announcement,
        "CUSTOM" => ChannelPreset::Custom,
        other => panic!("preset {other}"),
    }
}

#[test]
fn state_of_and_with_state_match_the_fixtures() {
    for (name, input, expected) in cases("stateOf") {
        let got = state_of(
            &rows(&input["rows"]),
            input["target"]["roleId"].as_str(),
            input["action"].as_str().unwrap(),
        );
        assert_eq!(got, state(&expected), "{name}");
    }
    for (name, input, expected) in cases("withState") {
        let got = with_state(
            &rows(&input["rows"]),
            input["target"]["roleId"].as_str(),
            "",
            input["action"].as_str().unwrap(),
            state(&input["state"]),
        );
        assert_eq!(out(&got), expected_rows(&expected), "{name}");
    }
}

#[test]
fn locks_match_the_fixtures() {
    for (name, input, expected) in cases("lockFor") {
        let target = input["target"]["roleId"]
            .is_string()
            .then(|| role(&input["target"]));
        let got = lock_for(
            &actor(&input["actor"]),
            target.as_ref(),
            input["action"].as_str().unwrap(),
            &rows(&input["rows"]),
            input["canView"].as_bool().unwrap(),
        );
        let want = (!expected.is_null()).then(|| {
            let blocked: Vec<OverrideState> = expected["blocked"]
                .as_array()
                .unwrap()
                .iter()
                .map(state)
                .collect();
            let reason = match expected["reason"].as_str().unwrap() {
                "MISSING_ACTION" => LockReason::MissingAction,
                "CANNOT_VIEW" => LockReason::CannotView,
                "HIGHER_ROLE_HAS_DENY" => LockReason::HigherRoleHasDeny,
                "HIGHER_ROLE_DENY" => LockReason::HigherRoleDeny,
                other => panic!("reason {other}"),
            };
            (blocked, reason)
        });
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn kept_allows_results_and_view_splitting_match_the_fixtures() {
    for (name, input, expected) in cases("withKeptAllows") {
        let (got, kept) = with_kept_allows(
            &rows(&input["rows"]),
            &rows(&input["stored"]),
            &roles(&input["roles"]),
            &actor(&input["actor"]),
        );
        assert_eq!(out(&got), expected_rows(&expected["rows"]), "{name}");
        assert_eq!(kept, strings(&expected["keptRoleIds"]), "{name}");
    }
    for (name, input, expected) in cases("resultForRole") {
        let got = result_for_role(
            &role(&input["role"]),
            &rows(&input["rows"]),
            input["isPrivate"].as_bool().unwrap(),
        );
        assert_eq!(got, strings(&expected), "{name}");
    }
    for (name, input, expected) in cases("splitView") {
        let (rest, view) = split_view(&rows(&input["rows"]));
        assert_eq!(out(&rest), expected_rows(&expected["rows"]), "{name}");
        assert_eq!(out(&view), expected_rows(&expected["view"]), "{name}");
    }
    for (name, input, expected) in cases("mergeView") {
        let got = merge_view(&rows(&input["rows"]), &rows(&input["view"]));
        assert_eq!(out(&got), expected_rows(&expected), "{name}");
    }
}

#[test]
fn presets_match_the_fixtures() {
    for (name, input, expected) in cases("detectPreset") {
        let got = presets::detect(&rows(&input["rows"]));
        assert_eq!(got.preset, preset(&expected["preset"]), "{name}");
        assert_eq!(
            got.post_role_ids,
            strings(&expected["postRoleIds"]),
            "{name}"
        );
        assert_eq!(
            got.members_can_attach,
            expected["membersCanAttach"].as_bool().unwrap(),
            "{name}"
        );
    }
    for (name, input, expected) in cases("buildPresetOverwrites") {
        let built = presets::build(
            preset(&input["preset"]),
            &strings(&input["postRoleIds"]),
            input["membersCanAttach"].as_bool().unwrap(),
            &roles(&input["roles"]),
            input["actorBestPosition"].as_i64(),
        );
        let got = merge_view(&built.overwrites, &rows(&input["viewRows"]));
        assert_eq!(out(&got), expected_rows(&expected), "{name}");
    }
}

const CREATE: &str = "CREATE_MESSAGE";

fn everyone_of(actions: &[&str]) -> Vec<String> {
    actions.iter().map(|a| (*a).to_owned()).collect()
}

/// A mod (rank 20) editing, with an Admin above and a Member below.
fn context(view_supported: bool) -> Context {
    let make = |id: &str, position: i64, actions: &[&str]| Role {
        id: id.into(),
        name: id.into(),
        position,
        actions: everyone_of(actions),
    };
    Context {
        roles: vec![
            make("admin", 10, &[VIEW, CREATE]),
            make("mod", 20, &[VIEW, CREATE, MANAGE]),
            make("member", 30, &[VIEW, CREATE]),
        ],
        actor: Actor {
            held: Some(everyone_of(&[VIEW, CREATE, MANAGE]).into_iter().collect()),
            best: Some(20),
            role_ids: ["mod".to_owned()].into(),
        },
        can_view: true,
        view_supported,
        overridable: view_supported.then(|| everyone_of(&[VIEW, CREATE, "SPEAK"])),
        voice: false,
        on_list: true,
        kept_on_list: None,
    }
}

fn draft(private: bool) -> AccessDraft {
    draft_from(
        "chan",
        AccessBase {
            revision: Some("r1".into()),
            server_private: Some(private),
            is_private: private,
            rows: Vec::new(),
            detected: DetectedPreset {
                preset: ChannelPreset::Normal,
                post_role_ids: Vec::new(),
                members_can_attach: true,
            },
            saved: ChannelPreset::Normal,
        },
    )
}

fn has_view(matrix: &AccessMatrix) -> bool {
    matrix
        .groups
        .iter()
        .flat_map(|group| &group.rows)
        .any(|row| row.action == VIEW)
}

#[test]
fn an_older_server_is_offered_no_view_control() {
    let old = context(false);
    let draft = draft(true);
    assert!(!has_view(&old.matrix(&draft, Some("member"))));
    let preview = old.preview(&draft);
    assert!(!preview.view_supported);
    assert!(preview.view_roles.is_empty());
    assert!(has_view(&context(true).matrix(&draft, Some("member"))));
    // @everyone has no View state anywhere: the private switch is its View.
    assert!(!has_view(&context(true).matrix(&draft, None)));
}

#[test]
fn a_change_is_dirty_until_it_is_cleared() {
    let context = context(true);
    let start = draft(false);
    assert!(!context.preview(&start).dirty);
    let changed = context.set_override(&start, Some("member"), CREATE, OverrideState::Deny);
    let preview = context.preview(&changed);
    assert!(preview.dirty);
    assert_eq!(preview.preset, ChannelPreset::Custom);
    assert!(context.matrix(&changed, Some("member")).clearable);
    let cleared = context.clear_overrides(&changed, Some("member"));
    assert!(context.preview(&cleared).overwrites.is_empty());
}

#[test]
fn a_locked_state_is_not_set() {
    let context = context(true);
    let start = draft(false);
    // An action the editor doesn't hold.
    let same = context.set_override(&start, Some("member"), "SPEAK", OverrideState::Deny);
    assert!(!context.preview(&same).dirty);
    // No deny on a role at or above the editor's own.
    let same = context.set_override(&start, Some("admin"), CREATE, OverrideState::Deny);
    assert!(!context.preview(&same).dirty);
}

#[test]
fn view_roles_and_hiding_the_channel_from_yourself() {
    let context = context(true);
    let mut start = draft(false);
    start.is_private = Some(true);
    let mut off_list = self::context(true);
    off_list.on_list = false;
    let preview = off_list.preview(&start);
    assert!(preview.privacy_changed);
    assert!(preview.dirty);
    let allowed = context.set_view(&start, "member", true);
    let preview = context.preview(&allowed);
    assert!(preview.view_allowed.iter().any(|name| name == "member"));
}

#[test]
fn rebasing_keeps_what_was_changed() {
    let context = context(true);
    let changed = context.set_override(&draft(false), Some("member"), CREATE, OverrideState::Deny);
    let mut newer = changed.base.clone();
    newer.revision = Some("r2".into());
    let rebased = rebase(&changed, newer);
    assert_eq!(rebased.base.revision.as_deref(), Some("r2"));
    assert_eq!(rebased.rows, changed.rows);
}
