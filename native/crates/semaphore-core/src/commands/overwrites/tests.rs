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
    let rebased = context.rebase(&changed, newer);
    assert_eq!(rebased.base.revision.as_deref(), Some("r2"));
    assert_eq!(rebased.rows, changed.rows);
}

// --- Rebasing after a 409: the three-way merge ---

fn role_row(id: &str, allow: &[&str], deny: &[&str]) -> OverwriteRow {
    OverwriteRow {
        target: OverwriteTarget::Role {
            role_id: id.into(),
            name: id.into(),
        },
        allow: everyone_of(allow),
        deny: everyone_of(deny),
        role_missing: false,
    }
}

/// A draft of a public channel that stores `rows`.
fn draft_of(rows: Vec<OverwriteRow>) -> AccessDraft {
    let context = context(true);
    let mut base = draft(false).base;
    base.detected = detect_editor(&rows, &context.roles, &context.actor);
    base.rows = rows;
    draft_from("chan", base)
}

/// What another admin saved over `draft`'s base.
fn theirs(draft: &AccessDraft, rows: Vec<OverwriteRow>, private: bool) -> AccessBase {
    let mut base = draft_of(rows).base;
    base.revision = Some("r2".into());
    base.is_private = private;
    base.server_private = Some(private);
    assert_ne!(base.revision, draft.base.revision);
    base
}

fn state_in(context: &Context, draft: &AccessDraft, role: &str, action: &str) -> OverrideState {
    state_of(&context.preview(draft).overwrites, Some(role), action)
}

#[test]
fn a_merge_keeps_both_admins_advanced_changes() {
    let context = context(true);
    let mine = context.set_override(
        &draft_of(vec![]),
        Some("member"),
        CREATE,
        OverrideState::Deny,
    );
    let base = theirs(&mine, vec![role_row("admin", &[VIEW], &[])], false);
    let merged = context.rebase(&mine, base);
    assert_eq!(
        state_in(&context, &merged, "member", CREATE),
        OverrideState::Deny
    );
    assert_eq!(
        state_in(&context, &merged, "admin", VIEW),
        OverrideState::Allow,
        "theirs is kept"
    );
    assert_eq!(context.preview(&merged).view_allowed, ["admin"]);
}

#[test]
fn a_merge_takes_the_drafts_value_where_it_differs_and_inherit_counts() {
    let context = context(true);
    let start = draft_of(vec![role_row("member", &[CREATE], &[])]);
    let mine = context.set_override(&start, Some("member"), CREATE, OverrideState::Inherit);
    // They keep my removed allow and add another.
    let base = theirs(
        &mine,
        vec![role_row("member", &[CREATE, "SPEAK"], &[])],
        false,
    );
    let merged = context.rebase(&mine, base);
    assert_eq!(
        state_in(&context, &merged, "member", CREATE),
        OverrideState::Inherit
    );
    assert_eq!(
        state_in(&context, &merged, "member", "SPEAK"),
        OverrideState::Allow
    );
}

#[test]
fn a_merge_keeps_their_rows_beside_a_picked_preset() {
    let context = context(true);
    let mut mine = draft_of(vec![]);
    mine.preset = ChannelPreset::ReadOnly;
    mine.post_role_ids = vec!["mod".into()];
    let written = context.preview(&mine).overwrites;
    assert!(!written.is_empty());
    let base = theirs(&mine, vec![role_row("member", &[], &["SPEAK"])], false);
    let merged = context.rebase(&mine, base);
    let preview = context.preview(&merged);
    for row in &written {
        for action in &row.deny {
            assert_eq!(
                state_of(&preview.overwrites, target_of(row), action),
                OverrideState::Deny,
                "{action}"
            );
        }
    }
    assert_eq!(
        state_in(&context, &merged, "member", "SPEAK"),
        OverrideState::Deny
    );
    assert_eq!(preview.preset, ChannelPreset::Custom, "detected again");
}

#[test]
fn a_merge_keeps_their_view_of_one_role_beside_my_view_of_another() {
    let context = context(true);
    let mine = context.set_view(&draft_of(vec![]), "member", true);
    let base = theirs(&mine, vec![role_row("admin", &[VIEW], &[])], false);
    let preview = context.preview(&context.rebase(&mine, base));
    assert_eq!(preview.view_allowed, ["admin", "member"]);
}

#[test]
fn a_merge_is_clean_when_nothing_of_mine_is_left() {
    let context = context(true);
    let mut mine = context.set_override(
        &draft_of(vec![]),
        Some("member"),
        CREATE,
        OverrideState::Deny,
    );
    mine.is_private = Some(true);
    let base = theirs(&mine, vec![role_row("member", &[], &[CREATE])], true);
    let merged = context.rebase(&mine, base);
    assert!(!context.preview(&merged).dirty);
}

#[test]
fn a_merge_takes_the_privacy_switch_the_same_way() {
    let context = context(true);
    let untouched = context.set_override(
        &draft_of(vec![]),
        Some("member"),
        CREATE,
        OverrideState::Deny,
    );
    let merged = context.rebase(&untouched, theirs(&untouched, vec![], true));
    assert!(context.preview(&merged).is_private);
    assert!(!context.preview(&merged).privacy_changed);
    let mut touched = draft_of(vec![]);
    touched.is_private = Some(true);
    let merged = context.rebase(&touched, theirs(&touched, vec![], false));
    assert!(context.preview(&merged).privacy_changed);
}

#[test]
fn a_merge_drops_a_deleted_roles_row_and_keeps_a_new_roles() {
    let mut context = context(true);
    let mine = context.set_override(
        &draft_of(vec![]),
        Some("member"),
        CREATE,
        OverrideState::Deny,
    );
    // "member" is deleted; "guests" is new.
    context.roles.retain(|role| role.id != "member");
    context.roles.push(Role {
        id: "guests".into(),
        name: "guests".into(),
        position: 40,
        actions: Vec::new(),
    });
    let base = theirs(&mine, vec![role_row("guests", &[VIEW], &[])], false);
    let merged = context.rebase(&mine, base);
    let rows = context.preview(&merged).overwrites;
    assert_eq!(
        rows.iter().map(target_of).collect::<Vec<_>>(),
        [Some("guests")]
    );
    assert!(!context.preview(&merged).dirty);
}

/// What this user changed is everything their save would write, the allows that keep the roles
/// above them included, as on the web.
#[test]
fn a_merge_counts_the_kept_allows_as_mine() {
    let context = context(true);
    let mine = context.set_override(&draft_of(vec![]), None, CREATE, OverrideState::Deny);
    let kept = context.preview(&mine).kept_role_ids;
    let above = kept.first().expect("a role above gets an allow").clone();
    let base = theirs(&mine, vec![role_row(&above, &[], &[CREATE])], false);
    let merged = context.rebase(&mine, base);
    assert_eq!(
        state_in(&context, &merged, &above, CREATE),
        OverrideState::Allow
    );
}

// --- Coverage the review named ---

#[test]
fn taking_away_the_role_that_shows_me_a_private_channel_is_said() {
    let mut context = context(true);
    context.actor.role_ids = ["mod".to_owned(), "member".to_owned()].into();
    context.on_list = false;
    let mut start = draft_of(vec![role_row("member", &[VIEW], &[])]);
    start.base.is_private = true;
    let without = context.set_view(&start, "member", false);
    assert!(context.preview(&without).hides_me);
    context.on_list = true;
    assert!(!context.preview(&without).hides_me);
}
