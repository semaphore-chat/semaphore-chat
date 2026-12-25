use super::*;
use ChannelPreset::{Announcement, Custom, ModsOnly, Normal, ReadOnly, Unknown};

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn detected(preset: ChannelPreset, posters: &[&str], attach: bool) -> DetectedPreset {
    DetectedPreset {
        preset,
        post_role_ids: strings(posters),
        members_can_attach: attach,
    }
}

fn row(target: Option<(&str, bool)>, allow: &[&str], deny: &[&str]) -> OverwriteRow {
    OverwriteRow {
        role_missing: target.is_some_and(|(_, missing)| missing),
        target: match target {
            None => OverwriteTarget::Everyone,
            Some((name, _)) => OverwriteTarget::Role {
                role_id: format!("r-{name}"),
                name: name.into(),
            },
        },
        allow: strings(allow),
        deny: strings(deny),
    }
}

#[test]
fn stored_presets_read_back_as_a_choice() {
    assert_eq!(shown_preset(Unknown), Custom);
    let stored = stored_choice(&detected(ReadOnly, &["b", "a", "a"], false));
    assert_eq!(stored.post_role_ids, strings(&["a", "b"]));
    // The attach switch is Normal's alone (#1307).
    assert!(stored.members_can_attach);
    assert!(!stored_choice(&detected(Normal, &[], false)).members_can_attach);
    assert_eq!(stored_choice(&detected(Unknown, &[], false)).preset, Custom);
}

#[test]
fn which_presets_build_a_set_and_have_posters() {
    for (preset, builds, posters) in [
        (Normal, true, false),
        (ReadOnly, true, true),
        (Announcement, true, true),
        (ModsOnly, false, false),
        (Custom, false, false),
        (Unknown, false, false),
    ] {
        assert_eq!(preset_builds(preset), builds, "{preset:?}");
        assert_eq!(preset_has_posters(preset), posters, "{preset:?}");
    }
}

#[test]
fn custom_shows_only_when_stored_or_chosen() {
    let base = vec![Normal, ReadOnly, Announcement, ModsOnly];
    assert_eq!(presets_offered(Normal, ReadOnly), base);
    let with_custom = vec![Normal, ReadOnly, Announcement, ModsOnly, Custom];
    assert_eq!(presets_offered(Custom, Normal), with_custom);
    assert_eq!(presets_offered(Normal, Custom), with_custom);
    assert_eq!(presets_offered(Unknown, Normal), with_custom);
}

#[test]
fn presets_say_why_they_are_off() {
    for (preset, chosen, missing, expected) in [
        (Normal, Normal, &[][..], None),
        (Normal, ReadOnly, &["ATTACH_FILES"], None),
        (ModsOnly, Normal, &[], Some("Coming soon")),
        (
            Custom,
            Normal,
            &[],
            Some("A custom set comes from the advanced editor"),
        ),
        (Custom, Custom, &[], None),
        (ReadOnly, Normal, &[], None),
        (
            ReadOnly,
            Normal,
            &["ATTACH_FILES", "CREATE_REACTION"],
            Some("You need attach files, add reactions to use this"),
        ),
        (
            Announcement,
            Normal,
            &["X_NEW"],
            Some("You need x_new to use this"),
        ),
    ] {
        assert_eq!(
            preset_block(preset, chosen, &strings(missing)).as_deref(),
            expected,
            "{preset:?}"
        );
    }
    let access = vec![PresetAccess {
        preset: ReadOnly,
        missing: strings(&["ATTACH_FILES"]),
    }];
    assert_eq!(missing_for(&access, ReadOnly), strings(&["ATTACH_FILES"]));
    assert!(missing_for(&access, Announcement).is_empty());
    assert!(can_turn_off_attach(&access));
    assert!(!can_turn_off_attach(&[PresetAccess {
        preset: Normal,
        missing: strings(&["ATTACH_FILES"]),
    }]));
}

#[test]
fn choosing_and_posting() {
    let stored = stored_choice(&detected(Normal, &[], true));
    // Picking a read-only kind starts with the default posters.
    let chosen = choose_preset(&stored, ReadOnly, &strings(&["mods", "admins"]));
    assert_eq!(chosen.post_role_ids, strings(&["admins", "mods"]));
    // Posters already picked stay when switching between the read-only kinds.
    let announce = choose_preset(&chosen, Announcement, &strings(&["other"]));
    assert_eq!(announce.post_role_ids, chosen.post_role_ids);
    // A chip toggles; twice is back where it was.
    let toggled = toggle_poster(&announce, "zeta");
    assert!(toggled.post_role_ids.contains(&"zeta".to_owned()));
    assert_eq!(toggle_poster(&toggled, "zeta"), announce);
    // Normal picked from another preset lets members attach; picked again it keeps the switch.
    let mut off = chosen.clone();
    off.members_can_attach = false;
    assert!(choose_preset(&off, Normal, &[]).members_can_attach);
    let mut normal_off = stored.clone();
    normal_off.members_can_attach = false;
    assert!(!choose_preset(&normal_off, Normal, &[]).members_can_attach);
}

#[test]
fn custom_sets_read_in_plain_words() {
    let rows = vec![
        row(None, &[], &["CREATE_MESSAGE", "ATTACH_FILES"]),
        row(Some(("Admin", false)), &["READ_CHANNEL"], &["X_NEW"]),
        row(Some(("old", true)), &["CREATE_MESSAGE"], &[]),
    ];
    let lines = strings(&[
        "@everyone: can't send messages, attach files",
        "Admin: can view channel; can't X_NEW",
        "Deleted role: can send messages",
    ]);
    assert_eq!(summarize(&rows), lines);
    let mut stored = strings(&["Private", "Custom"]);
    stored.extend(lines.clone());
    assert_eq!(
        stored_set_lines(lines.clone(), Some("Custom"), true),
        stored
    );
    assert_eq!(stored_set_lines(lines.clone(), None, false), lines);
    assert_eq!(
        stored_set_lines(Vec::new(), Some("Normal"), true),
        strings(&["Private", "Normal: everyone can talk"])
    );
    assert_eq!(
        stored_set_lines(Vec::new(), None, false),
        strings(&["Normal: everyone can talk"])
    );
}

#[test]
fn actions_and_locks_read_in_the_channels_words() {
    assert_eq!(channel_action_label(VIEW), "View channel");
    assert_eq!(channel_action_label("CREATE_MESSAGE"), "Send messages");
    assert_eq!(channel_action_label("X_NEW"), "X_NEW");
    assert_eq!(channel_action_description(VIEW), VIEW_DESCRIPTION);
    assert_eq!(channel_action_description("X_NEW"), "");
    for (reason, words) in [
        (
            LockReason::MissingAction,
            "You need the \"Attach files\" permission to change this.",
        ),
        (
            LockReason::CannotView,
            "Only people who can see this channel can change who sees it.",
        ),
        (
            LockReason::HigherRoleHasDeny,
            "Only someone above this role can change it.",
        ),
        (
            LockReason::HigherRoleDeny,
            "You can't deny this to a role at or above yours.",
        ),
        (
            LockReason::OnlySourceAbove,
            "Only someone above this role can take this away.",
        ),
    ] {
        assert_eq!(lock_text(reason, "ATTACH_FILES"), words);
    }
}

#[test]
fn who_sees_a_channel_in_words() {
    for (allowed, denied, private, words) in [
        (
            &[][..],
            &[][..],
            true,
            "Only people added in Private channels can see this channel.",
        ),
        (
            &["Mods", "Crew", "Admin"],
            &[],
            true,
            "Only people added in Private channels and people with Mods, Crew and Admin can see this channel.",
        ),
        (
            &[],
            &[],
            false,
            "Everyone in the community can see this channel.",
        ),
        (
            &[],
            &["Guests"],
            false,
            "Everyone in the community can see this channel, except people with Guests.",
        ),
        (
            &["Mods"],
            &["Guests"],
            false,
            "Everyone in the community can see this channel, except people with Guests. People who also have Mods still see it.",
        ),
    ] {
        assert_eq!(
            audience_text(&strings(allowed), &strings(denied), private),
            words
        );
    }
    assert_eq!(name_list(&[]), "");
    for (count, words) in [
        (Some(0), "No one already on its list keeps seeing it."),
        (Some(1), "1 person already on its list keeps seeing it."),
        (Some(3), "3 people already on its list keep seeing it."),
        (None, "People already on its list keep seeing it."),
    ] {
        assert_eq!(list_kept(count), words);
    }
}

#[test]
fn the_audience_warns_of_a_change_and_else_says_who_sees_it_now() {
    let open = AccessPreview {
        view_supported: true,
        ..AccessPreview::default()
    };
    assert_eq!(audience_warning(&open), None);
    assert_eq!(audience_now(&open), None);
    let private = AccessPreview {
        is_private: true,
        ..open.clone()
    };
    assert_eq!(
        audience_now(&private).as_deref(),
        Some("Only people added in Private channels can see this channel.")
    );
    assert_eq!(
        audience_now(&AccessPreview {
            view_supported: false,
            ..private.clone()
        }),
        None
    );
    let made_private = AccessPreview {
        privacy_changed: true,
        view_allowed: strings(&["Mods"]),
        newly_allowed: strings(&["Mods"]),
        kept_on_list: Some(3),
        ..private
    };
    assert_eq!(audience_now(&made_private), None);
    assert_eq!(
        audience_warning(&made_private).unwrap(),
        "After you save: Only people added in Private channels and people with Mods can see this channel. \
         3 people already on its list keep seeing it. The instance owner always sees it. \
         People with Mods can read everything already posted."
    );
    let made_public = AccessPreview {
        privacy_changed: true,
        ..open.clone()
    };
    assert_eq!(
        audience_warning(&made_public).unwrap(),
        "After you save: Everyone in the community can see this channel. \
         Anyone who can see it can read everything already posted."
    );
    let view_only = AccessPreview {
        view_changed: true,
        view_denied: strings(&["Guests"]),
        ..open
    };
    assert_eq!(
        audience_warning(&view_only).unwrap(),
        "After you save: Everyone in the community can see this channel, except people with Guests."
    );
}

#[test]
fn kept_and_allow_above_sentences_count_their_roles() {
    assert_eq!(
        kept_for(&strings(&["Admin"])),
        "Kept for Admin, which ranks at or above yours."
    );
    assert_eq!(
        kept_for(&strings(&["Admin", "Owner"])),
        "Kept for Admin, Owner, which rank at or above yours."
    );
    assert_eq!(
        allow_above_warning("Crew", &strings(&["Admin", "Owner"])),
        "People ranked at or above you who also have Crew would lose this, so the save would be refused. It can be allowed for Admin and Owner too."
    );
}
