//! The channel permission presets and the words about a channel's overrides, as every client
//! shows them (the web's `ChannelPermissionsPanel`). Which actions a user may deny, what a save
//! writes and who it locks out are `commands::overwrites`'; this is the choice on the simple
//! page and the sentences read off it. Card titles and descriptions stay in the apps.

use crate::commands::overwrites::VIEW;
use crate::model::{
    AccessPreview, ChannelPreset, DetectedPreset, LockReason, OverwriteRow, OverwriteTarget,
    PresetAccess, permission,
};

/// A preset this build doesn't know shows as Custom.
pub fn shown_preset(preset: ChannelPreset) -> ChannelPreset {
    match preset {
        ChannelPreset::Unknown => ChannelPreset::Custom,
        known => known,
    }
}

/// Whether choosing it builds a set (Normal, Read-only, Announcement).
pub fn preset_builds(preset: ChannelPreset) -> bool {
    matches!(
        preset,
        ChannelPreset::Normal | ChannelPreset::ReadOnly | ChannelPreset::Announcement
    )
}

/// Whether it has posters to choose.
pub fn preset_has_posters(preset: ChannelPreset) -> bool {
    matches!(
        preset,
        ChannelPreset::ReadOnly | ChannelPreset::Announcement
    )
}

/// The presets offered, in the web's order, with Custom only when the stored set (or the
/// choice) is one.
pub fn presets_offered(stored: ChannelPreset, chosen: ChannelPreset) -> Vec<ChannelPreset> {
    let mut presets = vec![
        ChannelPreset::Normal,
        ChannelPreset::ReadOnly,
        ChannelPreset::Announcement,
        ChannelPreset::ModsOnly,
    ];
    if [stored, chosen]
        .map(shown_preset)
        .contains(&ChannelPreset::Custom)
    {
        presets.push(ChannelPreset::Custom);
    }
    presets
}

/// What this user lacks to apply a preset (`PresetAccess`).
pub fn missing_for(access: &[PresetAccess], preset: ChannelPreset) -> Vec<String> {
    access
        .iter()
        .find(|entry| shown_preset(entry.preset) == shown_preset(preset))
        .map(|entry| entry.missing.clone())
        .unwrap_or_default()
}

/// Why a preset can't be chosen: Mods only isn't offered yet, Custom only shows what's stored,
/// and a read-only kind needs every action it denies (`missing`). Normal itself denies nothing:
/// only turning the attach switch off needs the permission ([`can_turn_off_attach`]).
pub fn preset_block(
    preset: ChannelPreset,
    chosen: ChannelPreset,
    missing: &[String],
) -> Option<String> {
    match shown_preset(preset) {
        ChannelPreset::ModsOnly => Some("Coming soon".into()),
        ChannelPreset::Custom if shown_preset(chosen) != ChannelPreset::Custom => {
            Some("A custom set comes from the advanced editor".into())
        }
        ChannelPreset::Custom | ChannelPreset::Normal => None,
        _ if !missing.is_empty() => Some(format!(
            "You need {} to use this",
            missing
                .iter()
                .map(|action| permission(action).map_or(action.as_str(), |info| info.label))
                .collect::<Vec<_>>()
                .join(", ")
                .to_lowercase()
        )),
        _ => None,
    }
}

/// Turning "Members can attach files" off denies it to @everyone: the server refuses to deny an
/// action the user lacks.
pub fn can_turn_off_attach(access: &[PresetAccess]) -> bool {
    missing_for(access, ChannelPreset::Normal).is_empty()
}

/// What the user picks: the preset, who may post (sorted, no repeats), and Normal's attach
/// switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetChoice {
    pub preset: ChannelPreset,
    pub post_role_ids: Vec<String>,
    pub members_can_attach: bool,
}

impl PresetChoice {
    pub fn normalized(mut self) -> Self {
        self.preset = shown_preset(self.preset);
        self.post_role_ids.sort();
        self.post_role_ids.dedup();
        self
    }
}

/// The stored set as a choice. The attach switch belongs to Normal: a read-only kind reads back
/// as "no attaching", which must not carry over (#1307).
pub fn stored_choice(detected: &DetectedPreset) -> PresetChoice {
    PresetChoice {
        preset: detected.preset,
        post_role_ids: detected.post_role_ids.clone(),
        members_can_attach: detected.members_can_attach
            || shown_preset(detected.preset) != ChannelPreset::Normal,
    }
    .normalized()
}

/// The choice after a preset is picked: a read-only kind with no posters yet starts with the
/// default ones, and Normal picked from another preset lets members attach.
pub fn choose_preset(
    choice: &PresetChoice,
    preset: ChannelPreset,
    default_posters: &[String],
) -> PresetChoice {
    let mut next = choice.clone();
    if preset == ChannelPreset::Normal && choice.preset != ChannelPreset::Normal {
        next.members_can_attach = true;
    }
    next.preset = preset;
    if preset_has_posters(preset) && next.post_role_ids.is_empty() {
        next.post_role_ids = default_posters.to_vec();
    }
    next.normalized()
}

/// A poster's chip or switch pressed.
pub fn toggle_poster(choice: &PresetChoice, role_id: &str) -> PresetChoice {
    let mut next = choice.clone();
    if next.post_role_ids.iter().any(|id| id == role_id) {
        next.post_role_ids.retain(|id| id != role_id);
    } else {
        next.post_role_ids.push(role_id.to_owned());
    }
    next.normalized()
}

/// An action's name in the channel's permissions.
pub const VIEW_LABEL: &str = "View channel";
/// What viewing lets someone do, in the channel's words.
pub const VIEW_DESCRIPTION: &str = "See the channel and everything in it.";

pub fn channel_action_label(action: &str) -> String {
    if action == VIEW {
        VIEW_LABEL.into()
    } else {
        permission(action).map_or_else(|| action.to_owned(), |info| info.label.to_owned())
    }
}

pub fn channel_action_description(action: &str) -> &'static str {
    match action {
        VIEW => VIEW_DESCRIPTION,
        other => permission(other).map_or("", |info| info.description),
    }
}

/// Why a control is locked.
pub fn lock_text(reason: LockReason, action: &str) -> String {
    match reason {
        LockReason::MissingAction => format!(
            "You need the \"{}\" permission to change this.",
            channel_action_label(action)
        ),
        LockReason::CannotView => {
            "Only people who can see this channel can change who sees it.".into()
        }
        LockReason::HigherRoleHasDeny => "Only someone above this role can change it.".into(),
        LockReason::HigherRoleDeny => "You can't deny this to a role at or above yours.".into(),
        LockReason::OnlySourceAbove => "Only someone above this role can take this away.".into(),
    }
}

/// "A, B and C".
pub fn name_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// A row's name in the summary: "@everyone", the role's name, or "Deleted role".
pub fn target_name(row: &OverwriteRow) -> String {
    match &row.target {
        OverwriteTarget::Everyone => "@everyone".into(),
        OverwriteTarget::Role { .. } if row.role_missing => "Deleted role".into(),
        OverwriteTarget::Role { name, .. } => name.clone(),
    }
}

/// `summarizeOverwrites`: "@everyone: can't send messages, attach files".
pub fn summarize(overwrites: &[OverwriteRow]) -> Vec<String> {
    let list = |actions: &[String]| {
        actions
            .iter()
            .map(|action| {
                if action == VIEW {
                    VIEW_LABEL.to_lowercase()
                } else {
                    permission(action)
                        .map_or_else(|| action.clone(), |info| info.label.to_lowercase())
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    overwrites
        .iter()
        .map(|row| {
            let parts: Vec<String> = [
                (!row.allow.is_empty()).then(|| format!("can {}", list(&row.allow))),
                (!row.deny.is_empty()).then(|| format!("can't {}", list(&row.deny))),
            ]
            .into_iter()
            .flatten()
            .collect();
            format!("{}: {}", target_name(row), parts.join("; "))
        })
        .collect()
}

/// The stored set in words, for a refused save: Private, its preset's name (the app's, where it
/// is one), then each override's [`summarize`] line.
pub fn stored_set_lines(
    summary: Vec<String>,
    preset_name: Option<&str>,
    private: bool,
) -> Vec<String> {
    let private = private.then(|| "Private".to_owned());
    if summary.is_empty() {
        return private
            .into_iter()
            .chain(["Normal: everyone can talk".to_owned()])
            .collect();
    }
    private
        .into_iter()
        .chain(preset_name.map(str::to_owned))
        .chain(summary)
        .collect()
}

/// Plain words for who sees a channel: the roles its View entries allow and deny.
pub fn audience_text(allowed: &[String], denied: &[String], private: bool) -> String {
    let allowed = name_list(allowed);
    if private {
        return if allowed.is_empty() {
            "Only people added in Private channels can see this channel.".into()
        } else {
            format!(
                "Only people added in Private channels and people with {allowed} can see this channel."
            )
        };
    }
    let denied = name_list(denied);
    if denied.is_empty() {
        return "Everyone in the community can see this channel.".into();
    }
    let still = if allowed.is_empty() {
        String::new()
    } else {
        format!(" People who also have {allowed} still see it.")
    };
    format!("Everyone in the community can see this channel, except people with {denied}.{still}")
}

/// What making a channel private keeps of its list. An older server doesn't count it.
pub fn list_kept(count: Option<u32>) -> String {
    match count {
        Some(0) => "No one already on its list keeps seeing it.".into(),
        Some(1) => "1 person already on its list keeps seeing it.".into(),
        Some(count) => format!("{count} people already on its list keep seeing it."),
        None => "People already on its list keep seeing it.".into(),
    }
}

/// What saving the draft would change about who sees the channel, to warn with.
pub fn audience_warning(preview: &AccessPreview) -> Option<String> {
    if !preview.privacy_changed && !preview.view_changed {
        return None;
    }
    let words = audience_text(
        &preview.view_allowed,
        &preview.view_denied,
        preview.is_private,
    );
    let mut line = format!("After you save: {words}");
    if preview.privacy_changed && preview.is_private {
        line.push_str(&format!(
            " {} The instance owner always sees it.",
            list_kept(preview.kept_on_list)
        ));
    }
    if preview.is_private {
        if !preview.newly_allowed.is_empty() {
            line.push_str(&format!(
                " People with {} can read everything already posted.",
                name_list(&preview.newly_allowed)
            ));
        }
    } else if preview.privacy_changed {
        line.push_str(" Anyone who can see it can read everything already posted.");
    }
    Some(line)
}

/// Who sees a restricted channel now, where nothing about that is unsaved.
pub fn audience_now(preview: &AccessPreview) -> Option<String> {
    let restricted =
        preview.is_private || !preview.view_allowed.is_empty() || !preview.view_denied.is_empty();
    (!preview.privacy_changed && !preview.view_changed && preview.view_supported && restricted)
        .then(|| {
            audience_text(
                &preview.view_allowed,
                &preview.view_denied,
                preview.is_private,
            )
        })
}

/// Who the save keeps allowed, for one role or several.
pub fn kept_for(names: &[String]) -> String {
    let rank = if names.len() == 1 { "ranks" } else { "rank" };
    format!(
        "Kept for {}, which {rank} at or above yours.",
        names.join(", ")
    )
}

/// Why a denial on `role` needs an Allow for the roles `names`.
pub fn allow_above_warning(role: &str, names: &[String]) -> String {
    format!(
        "People ranked at or above you who also have {role} would lose this, so the save would be refused. It can be allowed for {} too.",
        name_list(names)
    )
}

#[cfg(test)]
#[path = "channel_presets_tests.rs"]
mod tests;
