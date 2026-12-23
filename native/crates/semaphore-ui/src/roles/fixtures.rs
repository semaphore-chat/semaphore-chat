//! What the channel editor's stories and tests give it besides the view: core's rules.

use semaphore_core::commands::overwrites::{Actor, Context as Rules, VIEW, channel_actions};
use semaphore_core::commands::presets::Role as PresetRole;
use semaphore_core::model::{AccessBase, ChannelOverwritesView};

/// The rules the editor of `view` works with: the roles as it lists them, each able to do what a
/// channel's members do, and the person editing as the view's locks have them.
pub(super) fn access_for(view: &ChannelOverwritesView) -> (Rules, AccessBase) {
    let roles: Vec<PresetRole> = view
        .roles
        .iter()
        .map(|role| PresetRole {
            id: role.id.clone(),
            name: role.name.clone(),
            position: role.position.into(),
            actions: channel_actions().map(str::to_owned).collect(),
        })
        .collect();
    // The lowest-ranked role the editor can't change is their own; none: the owner.
    let own = view
        .roles
        .iter()
        .filter(|role| !role.below_me)
        .max_by_key(|role| role.position);
    let missing: Vec<&String> = view
        .preset_access
        .iter()
        .flat_map(|access| &access.missing)
        .collect();
    let actor = Actor {
        held: own.is_some().then(|| {
            channel_actions()
                .filter(|action| !missing.iter().any(|m| m == action))
                .map(str::to_owned)
                .collect()
        }),
        best: own.map(|role| role.position.into()),
        role_ids: own.map(|role| role.id.clone()).into_iter().collect(),
    };
    let view_supported = view
        .overridable_actions
        .as_ref()
        .is_some_and(|list| list.iter().any(|a| a == VIEW));
    (
        Rules {
            roles,
            actor,
            can_view: view.can_view,
            view_supported,
            overridable: view.overridable_actions.clone(),
            voice: view.voice,
            on_list: true,
            kept_on_list: view.is_private.then_some(0).or(Some(3)),
            role_unknown: false,
        },
        AccessBase {
            revision: view.revision.clone(),
            server_private: view_supported.then_some(view.is_private),
            is_private: view.is_private,
            rows: view.overwrites.clone(),
            detected: view.detected.clone(),
            saved: view.preset,
        },
    )
}

/// As a current server answers: View entries too.
pub(super) fn current(view: ChannelOverwritesView) -> ChannelOverwritesView {
    ChannelOverwritesView {
        overridable_actions: Some(channel_actions().map(str::to_owned).collect()),
        ..view
    }
}
