//! A channel's permissions editor (#1306): the rules of the per-role allow / inherit / deny matrix,
//! the draft a UI edits and what saving it writes. The Rust mirror of
//! `shared/src/permissions/channel-overwrites.ts` and `channel-editor.ts` (held to them by
//! `__fixtures__/overwrites.json`) and of the web's `data/channelAccessDraft.ts`, so that no app
//! holds rules of its own. The server stays the authority: these say what it would refuse.
//!
//! Positions follow the backend: a lower position is a higher rank.

use std::collections::BTreeSet;

use super::community_admin::OpKey;
use super::moderation::{W5bValue, keys};
use super::permissions::action_names;
use super::presets::{self, Role};
use crate::cache::{CacheValue, keys as shared};
use crate::client::{Core, State};
use crate::model::{
    AccessBase, AccessDraft, AccessMatrix, AccessPreview, AdminActionKind, ChannelPreset,
    ControlLock, DetectedPreset, LoadState, LockReason, MatrixGroup, MatrixRow, OverrideState,
    OverwriteRow, OverwriteTarget, ViewKey, ViewRole,
};
use crate::platform::CoreError;
use semaphore_wire::enums::{ChannelType, OverwriteTarget as WireTarget};
use semaphore_wire::types as wire;

pub const VIEW: &str = "READ_CHANNEL";

const MANAGE: &str = "MANAGE_CHANNEL_PERMISSIONS";

/// What a refused save says: the editor keeps the draft and shows what is stored now.
pub const ACCESS_CONFLICT: &str = "Someone else changed this channel's permissions. Your changes are now on top of theirs: check them, then save again.";
/// Instead, when theirs already had everything that was changed here.
pub const ACCESS_CONFLICT_NOTHING_LEFT: &str =
    "Someone else changed this channel's permissions, and nothing of yours is left to save.";

/// A stored row is of a role that hasn't been read yet: a save would leave it out.
pub const ROLE_LOADING: &str = "A new role is still loading.";

/// What a save that only half landed says (an older server takes the privacy apart).
pub const SAVED_CHANNEL_NOT_PERMISSIONS: &str =
    "The channel was saved, but its permissions weren't. Try again.";
pub const SAVED_PERMISSIONS_NOT_CHANNEL: &str =
    "The permissions were saved, but the channel wasn't. Try again.";

/// `CHANNEL_ACTION_GROUPS`: id, whether only voice channels have it, and the actions in order.
pub const ACTION_GROUPS: &[(&str, bool, &[&str])] = &[
    ("general", false, &[VIEW]),
    (
        "chat",
        false,
        &[
            "CREATE_MESSAGE",
            "ATTACH_FILES",
            "CREATE_REACTION",
            "PIN_MESSAGE",
            "UNPIN_MESSAGE",
            "DELETE_ANY_MESSAGE",
        ],
    ),
    (
        "voice",
        true,
        &[
            "JOIN_CHANNEL",
            "SPEAK",
            "VIDEO",
            "SCREEN_SHARE",
            "MUTE_PARTICIPANT",
            "CAPTURE_REPLAY",
        ],
    ),
];

/// `CHANNEL_ACTIONS`: what the engine resolves per channel, in order.
pub fn channel_actions() -> impl Iterator<Item = &'static str> {
    ACTION_GROUPS
        .iter()
        .flat_map(|(_, _, actions)| actions.iter().copied())
        .chain(["READ_MESSAGE", "READ_SOUNDBOARD_SOUND"])
}

/// The person editing.
#[derive(Debug, Clone, Default)]
pub struct Actor {
    /// The union of their community role actions; `None` for the instance owner (all of them).
    pub held: Option<BTreeSet<String>>,
    /// Their highest rank (lowest position); `None` for the instance owner.
    pub best: Option<i64>,
    pub role_ids: BTreeSet<String>,
}

impl Actor {
    pub fn holds(&self, action: &str) -> bool {
        self.held.as_ref().is_none_or(|held| held.contains(action))
    }
}

/// `None` is @everyone.
pub type Target<'a> = Option<&'a str>;

pub fn target_of(row: &OverwriteRow) -> Target<'_> {
    match &row.target {
        OverwriteTarget::Everyone => None,
        OverwriteTarget::Role { role_id, .. } => Some(role_id),
    }
}

fn row_for<'a>(rows: &'a [OverwriteRow], target: Target<'_>) -> Option<&'a OverwriteRow> {
    rows.iter().find(|row| target_of(row) == target)
}

/// `stateOf`.
pub fn state_of(rows: &[OverwriteRow], target: Target<'_>, action: &str) -> OverrideState {
    let Some(row) = row_for(rows, target) else {
        return OverrideState::Inherit;
    };
    if row.allow.iter().any(|a| a == action) {
        OverrideState::Allow
    } else if row.deny.iter().any(|a| a == action) {
        OverrideState::Deny
    } else {
        OverrideState::Inherit
    }
}

/// `withState`: one action of one target set. Other actions stay; a row left empty is dropped.
/// `name` is the role's, for a row this makes.
pub fn with_state(
    rows: &[OverwriteRow],
    target: Target<'_>,
    name: &str,
    action: &str,
    state: OverrideState,
) -> Vec<OverwriteRow> {
    let index = rows.iter().position(|row| target_of(row) == target);
    let mut next = match index {
        Some(index) => rows[index].clone(),
        None => OverwriteRow {
            target: match target {
                None => OverwriteTarget::Everyone,
                Some(role_id) => OverwriteTarget::Role {
                    role_id: role_id.to_owned(),
                    name: name.to_owned(),
                },
            },
            allow: Vec::new(),
            deny: Vec::new(),
            role_missing: false,
        },
    };
    next.allow.retain(|a| a != action);
    next.deny.retain(|a| a != action);
    match state {
        OverrideState::Allow => next.allow.push(action.to_owned()),
        OverrideState::Deny => next.deny.push(action.to_owned()),
        OverrideState::Inherit => {}
    }
    let empty = next.allow.is_empty() && next.deny.is_empty();
    let mut result = rows.to_vec();
    match index {
        Some(index) if empty => {
            result.remove(index);
        }
        Some(index) => result[index] = next,
        None if !empty => result.push(next),
        None => {}
    }
    result
}

fn only(rows: &[OverwriteRow], wanted: impl Fn(&str) -> bool) -> Vec<OverwriteRow> {
    rows.iter()
        .map(|row| {
            let keep = |actions: &[String]| -> Vec<String> {
                actions.iter().filter(|a| wanted(a)).cloned().collect()
            };
            OverwriteRow {
                allow: keep(&row.allow),
                deny: keep(&row.deny),
                ..row.clone()
            }
        })
        .filter(|row| !row.allow.is_empty() || !row.deny.is_empty())
        .collect()
}

/// `splitView`: the rows without their View entries, and only those.
pub fn split_view(rows: &[OverwriteRow]) -> (Vec<OverwriteRow>, Vec<OverwriteRow>) {
    (only(rows, |a| a != VIEW), only(rows, |a| a == VIEW))
}

/// `mergeView`: `rows` with its View entries replaced by those of `view`.
pub fn merge_view(rows: &[OverwriteRow], view: &[OverwriteRow]) -> Vec<OverwriteRow> {
    let mut result = split_view(rows).0;
    for row in split_view(view).1 {
        let target = target_of(&row);
        let name = match &row.target {
            OverwriteTarget::Role { name, .. } => name.clone(),
            OverwriteTarget::Everyone => String::new(),
        };
        result = with_state(&result, target, &name, VIEW, state_of(view, target, VIEW));
    }
    result
}

/// `lockFor`: `None`, or which states may not be chosen for this action, and why. `target` is
/// `None` for @everyone.
pub fn lock_for(
    actor: &Actor,
    target: Option<&Role>,
    action: &str,
    rows: &[OverwriteRow],
    can_view: bool,
) -> Option<(Vec<OverrideState>, LockReason)> {
    let best = actor.best?;
    let all = vec![
        OverrideState::Allow,
        OverrideState::Inherit,
        OverrideState::Deny,
    ];
    if !actor.holds(action) {
        return Some((all, LockReason::MissingAction));
    }
    if action == VIEW && !can_view {
        return Some((all, LockReason::CannotView));
    }
    let role = target.filter(|role| role.position <= best)?;
    if row_for(rows, Some(&role.id)).is_some_and(|row| !row.deny.is_empty()) {
        return Some((all, LockReason::HigherRoleHasDeny));
    }
    Some((vec![OverrideState::Deny], LockReason::HigherRoleDeny))
}

fn by_rank<'a>(roles: impl IntoIterator<Item = &'a Role>) -> Vec<&'a Role> {
    let mut roles: Vec<&Role> = roles.into_iter().collect();
    roles.sort_by(|a, b| (a.position, &a.id).cmp(&(b.position, &b.id)));
    roles
}

/// `withKeptAllows`: an allow for each role at or above the actor that would newly lose an action
/// through an @everyone deny, compared with the stored rows. The ids of those roles come back.
pub fn with_kept_allows(
    rows: &[OverwriteRow],
    stored: &[OverwriteRow],
    roles: &[Role],
    actor: &Actor,
) -> (Vec<OverwriteRow>, Vec<String>) {
    let mut result = rows.to_vec();
    let mut kept = Vec::new();
    let denies: Vec<&String> = row_for(rows, None)
        .map(|row| row.deny.iter().filter(|a| actor.holds(a)).collect())
        .unwrap_or_default();
    let Some(best) = actor.best else {
        return (result, kept);
    };
    let everyone = row_for(stored, None);
    for role in by_rank(roles.iter().filter(|role| role.position <= best)) {
        let target = Some(role.id.as_str());
        let own = row_for(&result, target);
        if own.is_some_and(|row| !row.deny.is_empty()) {
            continue;
        }
        let before = row_for(stored, target);
        let lost: Vec<&String> = denies
            .iter()
            .copied()
            .filter(|a| {
                !own.is_some_and(|row| row.allow.contains(a))
                    && !before.is_some_and(|row| row.allow.contains(a) || row.deny.contains(a))
                    && (everyone.is_some_and(|row| row.allow.contains(a))
                        || (role.actions.contains(a)
                            && !everyone.is_some_and(|row| row.deny.contains(a))))
            })
            .collect();
        if lost.is_empty() {
            continue;
        }
        for action in lost {
            result = with_state(&result, target, &role.name, action, OverrideState::Allow);
        }
        kept.push(role.id.clone());
    }
    (result, kept)
}

/// `resultForRole`: the channel actions someone holding only `role` gets with these rows; empty
/// when they can't see it. The member list of a private channel is not considered.
pub fn result_for_role(role: &Role, rows: &[OverwriteRow], is_private: bool) -> Vec<String> {
    let everyone = row_for(rows, None);
    let own = row_for(rows, Some(&role.id));
    let has = |list: Option<&Vec<String>>| list.is_some_and(|l| l.iter().any(|a| a == VIEW));
    let mut visible = !is_private && !has(everyone.map(|row| &row.deny));
    if has(own.map(|row| &row.allow)) {
        visible = true;
    } else if has(own.map(|row| &row.deny)) {
        visible = false;
    }
    if !visible {
        return Vec::new();
    }
    let mut result: BTreeSet<&str> = role
        .actions
        .iter()
        .map(String::as_str)
        .filter(|a| channel_actions().any(|known| known == *a))
        .collect();
    for row in [everyone, own].into_iter().flatten() {
        for action in &row.deny {
            result.remove(action.as_str());
        }
        result.extend(row.allow.iter().map(String::as_str));
    }
    result.insert(VIEW);
    channel_actions()
        .filter(|a| result.contains(a))
        .map(str::to_owned)
        .collect()
}

/// Whether two sets say the same, whatever their order.
pub fn same_rows(a: &[OverwriteRow], b: &[OverwriteRow]) -> bool {
    let key = |rows: &[OverwriteRow]| {
        let mut keys: Vec<(Option<String>, BTreeSet<String>, BTreeSet<String>)> = rows
            .iter()
            .map(|row| {
                (
                    target_of(row).map(str::to_owned),
                    row.allow.iter().cloned().collect(),
                    row.deny.iter().cloned().collect(),
                )
            })
            .collect();
        keys.sort();
        keys
    };
    key(a) == key(b)
}

/// The lowest rank that could have written a preset: that of the lowest role that manages
/// permissions, or the user's own if lower.
fn author_position(roles: &[Role], actor: &Actor) -> Option<i64> {
    roles
        .iter()
        .filter(|role| role.actions.iter().any(|a| a == MANAGE))
        .map(|role| role.position)
        .chain(actor.best)
        .max()
}

fn custom() -> DetectedPreset {
    DetectedPreset {
        preset: ChannelPreset::Custom,
        post_role_ids: Vec::new(),
        members_can_attach: true,
    }
}

/// `detectEditorPreset`: `detectPreset`, but Custom as well when rebuilding the preset would
/// drop an allow.
pub fn detect_editor(rows: &[OverwriteRow], roles: &[Role], actor: &Actor) -> DetectedPreset {
    let found = presets::detect(rows);
    if found.preset == ChannelPreset::Custom {
        return found;
    }
    let built = presets::build(
        found.preset,
        &found.post_role_ids,
        found.members_can_attach,
        roles,
        author_position(roles, actor),
    )
    .overwrites;
    let drops = split_view(rows).0.iter().any(|row| {
        let target = target_of(row);
        target.is_some()
            && row
                .allow
                .iter()
                .any(|a| !row_for(&built, target).is_some_and(|b| b.allow.contains(a)))
    });
    if drops { custom() } else { found }
}

/// Without the rows of roles that have been deleted: the server refuses them.
fn of_roles(rows: &[OverwriteRow], roles: &[Role]) -> Vec<OverwriteRow> {
    rows.iter()
        .filter(|row| target_of(row).is_none_or(|id| roles.iter().any(|role| role.id == id)))
        .cloned()
        .collect()
}

/// `presetChanged`: the draft is a preset the builder makes, and differs from what is stored.
fn preset_changed(draft: &AccessDraft) -> bool {
    let stored = &draft.base.detected;
    match draft.preset {
        ChannelPreset::Normal | ChannelPreset::ReadOnly | ChannelPreset::Announcement => {}
        _ => return false,
    }
    if draft.preset != stored.preset {
        return true;
    }
    if draft.preset == ChannelPreset::Normal {
        return draft.members_can_attach != stored.members_can_attach;
    }
    let set = |ids: &[String]| ids.iter().cloned().collect::<BTreeSet<_>>();
    set(&draft.post_role_ids) != set(&stored.post_role_ids)
}

/// The set a save of this draft would write.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftSet {
    pub rows: Vec<OverwriteRow>,
    pub preset: ChannelPreset,
    pub kept_role_ids: Vec<String>,
}

/// `draftSet`.
pub fn draft_set(draft: &AccessDraft, roles: &[Role], actor: &Actor) -> DraftSet {
    let stored_rows = &draft.base.rows;
    let stored = &draft.base.detected;
    // A save that leaves what the preset covers as it is keeps the stored preset value.
    let named = |mut set: DraftSet| {
        if same_rows(
            &split_view(&set.rows).0,
            &split_view(&of_roles(stored_rows, roles)).0,
        ) {
            set.preset = draft.base.saved;
        }
        set
    };
    if let Some(rows) = &draft.rows {
        let (rows, kept_role_ids) =
            with_kept_allows(&of_roles(rows, roles), stored_rows, roles, actor);
        let preset = detect_editor(&rows, roles, actor).preset;
        return named(DraftSet {
            rows,
            preset,
            kept_role_ids,
        });
    }
    if !preset_changed(draft) {
        return named(DraftSet {
            rows: of_roles(&merge_view(stored_rows, &draft.view), roles),
            preset: stored.preset,
            kept_role_ids: Vec::new(),
        });
    }
    let built = presets::build(
        draft.preset,
        &draft.post_role_ids,
        draft.members_can_attach,
        roles,
        actor.best,
    );
    let mut rows = built.overwrites;
    if built.preset == stored.preset && built.preset != ChannelPreset::Normal {
        // The partial allows of the stored set, which this user's rank may not reach.
        let denies = presets::denies(built.preset, false).len();
        let missing: Vec<OverwriteRow> = split_view(stored_rows)
            .0
            .into_iter()
            .filter(|row| {
                target_of(row).is_some()
                    && row.allow.len() < denies
                    && row_for(&rows, target_of(row)).is_none()
            })
            .collect();
        rows.extend(missing);
    }
    named(DraftSet {
        rows: of_roles(&merge_view(&rows, &draft.view), roles),
        preset: built.preset,
        kept_role_ids: built.auto_allowed_role_ids,
    })
}

fn permissions_changed(draft: &AccessDraft, roles: &[Role], actor: &Actor) -> bool {
    let view = |rows: &[OverwriteRow]| split_view(rows).1;
    if draft.rows.is_some() {
        !same_rows(
            &draft_set(draft, roles, actor).rows,
            &of_roles(&draft.base.rows, roles),
        )
    } else {
        preset_changed(draft) || !same_rows(&draft.view, &view(&draft.base.rows))
    }
}

/// The draft that shows what is stored.
pub fn draft_from(channel_id: &str, base: AccessBase) -> AccessDraft {
    let detected = base.detected.clone();
    AccessDraft {
        channel_id: channel_id.to_owned(),
        preset: detected.preset,
        post_role_ids: detected.post_role_ids,
        // The attach switch belongs to Normal: a read-only kind reads back as "no attaching".
        members_can_attach: detected.preset != ChannelPreset::Normal || detected.members_can_attach,
        view: split_view(&base.rows).1,
        rows: None,
        is_private: None,
        base,
    }
}

/// What the editor knows about the channel and the person editing.
#[derive(Debug, Clone, Default)]
pub struct Context {
    pub roles: Vec<Role>,
    pub actor: Actor,
    pub can_view: bool,
    pub view_supported: bool,
    pub overridable: Option<Vec<String>>,
    pub voice: bool,
    /// This user is on the private channel's member list (true until it has loaded).
    pub on_list: bool,
    pub kept_on_list: Option<u32>,
    /// A stored row is of a role not among `roles`: nothing is edited or saved until it is.
    pub role_unknown: bool,
}

impl Context {
    /// `rebaseDraft`: the draft moved onto what is now stored (after a 409 or a half-saved
    /// change), so that two admins editing at once keep both changes. For each target and
    /// action, the draft's value where it differs from the base it started from, and the stored
    /// one everywhere else; the Private switch likewise.
    pub fn rebase(&self, draft: &AccessDraft, to: AccessBase) -> AccessDraft {
        let is_private = draft.is_private.filter(|p| *p != draft.base.is_private);
        // The stored rows are as they were: the draft stands as it was made.
        if same_rows(&draft.base.rows, &to.rows) && draft.base.detected == to.detected {
            return AccessDraft {
                base: to,
                is_private,
                ..draft.clone()
            };
        }
        // A role deleted meanwhile takes its rows with it.
        let exists = |id: &str| {
            self.role(id).is_some() || to.rows.iter().any(|row| target_of(row) == Some(id))
        };
        let was = &draft.base.rows;
        let mine = self.chosen_rows(draft);
        let mut merged = to.rows.clone();
        for row in was.iter().chain(&mine) {
            let target = target_of(row);
            if target.is_some_and(|id| !exists(id)) {
                continue;
            }
            let name = match &row.target {
                OverwriteTarget::Role { name, .. } => name.as_str(),
                OverwriteTarget::Everyone => "",
            };
            for action in row.allow.iter().chain(&row.deny) {
                let chosen = state_of(&mine, target, action);
                if chosen != state_of(was, target, action) {
                    merged = with_state(&merged, target, name, action, chosen);
                }
            }
        }
        let start = draft_from(&draft.channel_id, to);
        let (rest, view) = split_view(&merged);
        let next = if same_rows(&rest, &split_view(&start.base.rows).0) {
            AccessDraft { view, ..start }
        } else {
            self.with_rows(&start, merged)
        };
        AccessDraft { is_private, ..next }
    }

    /// `chosenRows`: what the user chose, and none of what a save adds by itself: the advanced
    /// editor's rows; for a preset pick, what the preset writes without the allows of a role at
    /// or above the user that the base didn't already have.
    fn chosen_rows(&self, draft: &AccessDraft) -> Vec<OverwriteRow> {
        if let Some(rows) = &draft.rows {
            return of_roles(rows, &self.roles);
        }
        let set = draft_set(draft, &self.roles, &self.actor);
        let mut rows = set.rows.clone();
        let above = |role: &&Role| self.actor.best.is_some_and(|best| role.position <= best);
        for role in self.roles.iter().filter(above) {
            let target = Some(role.id.as_str());
            let Some(row) = row_for(&set.rows, target) else {
                continue;
            };
            for action in row.allow.iter().filter(|a| *a != VIEW) {
                if state_of(&draft.base.rows, target, action) != OverrideState::Allow {
                    rows = with_state(&rows, target, "", action, OverrideState::Inherit);
                }
            }
        }
        rows
    }

    fn role(&self, id: &str) -> Option<&Role> {
        self.roles.iter().find(|role| role.id == id)
    }

    fn offered(&self, action: &str, target: Target<'_>) -> bool {
        if action == VIEW {
            return self.view_supported && target.is_some();
        }
        self.overridable
            .as_ref()
            .is_none_or(|list| list.iter().any(|a| a == action))
    }

    fn private(draft: &AccessDraft) -> bool {
        draft.is_private.unwrap_or(draft.base.is_private)
    }

    /// `controlLock`: `lockFor`, and an allow on a role at or above the actor that is the only
    /// thing giving it that action can't be taken away.
    pub fn control_lock(
        &self,
        draft: &AccessDraft,
        role: Option<&Role>,
        action: &str,
    ) -> ControlLock {
        let stored = &draft.base.rows;
        let lock = lock_for(&self.actor, role, action, stored, self.can_view);
        if let Some((blocked, reason)) = &lock
            && blocked.len() == 3
        {
            return ControlLock {
                disabled: true,
                blocked: Vec::new(),
                reason: Some(*reason),
            };
        }
        if let (Some(role), Some(best)) = (role, self.actor.best) {
            let top = self.roles.iter().all(|r| r.position >= best);
            let target = Some(role.id.as_str());
            if !top
                && role.position <= best
                && state_of(stored, target, action) == OverrideState::Allow
            {
                let without =
                    with_state(stored, target, &role.name, action, OverrideState::Inherit);
                let private = action == VIEW && Self::private(draft);
                if !result_for_role(role, &without, private)
                    .iter()
                    .any(|a| a == action)
                {
                    return ControlLock {
                        disabled: true,
                        blocked: Vec::new(),
                        reason: Some(LockReason::OnlySourceAbove),
                    };
                }
            }
        }
        match lock {
            None => ControlLock::default(),
            Some((mut blocked, reason)) => {
                blocked.retain(|state| *state != OverrideState::Inherit);
                ControlLock {
                    disabled: false,
                    blocked,
                    reason: Some(reason),
                }
            }
        }
    }

    /// `rolesAboveToAllow`: who needs an allow for a newly drafted deny on a lower role to save.
    pub fn roles_above_to_allow(
        &self,
        draft: &AccessDraft,
        rows: &[OverwriteRow],
        role: &Role,
        action: &str,
    ) -> Vec<&Role> {
        let stored = &draft.base.rows;
        let target = Some(role.id.as_str());
        let Some(best) = self.actor.best else {
            return Vec::new();
        };
        if role.position <= best
            || self.roles.iter().all(|r| r.position >= best)
            || state_of(stored, target, action) == OverrideState::Deny
            || state_of(rows, target, action) != OverrideState::Deny
        {
            return Vec::new();
        }
        let private = action == VIEW && Self::private(draft);
        if !result_for_role(role, stored, private)
            .iter()
            .any(|a| a == action)
        {
            return Vec::new();
        }
        by_rank(self.roles.iter().filter(|r| {
            r.position <= best
                && state_of(rows, Some(&r.id), action) != OverrideState::Allow
                && !row_for(stored, Some(&r.id)).is_some_and(|row| !row.deny.is_empty())
        }))
    }

    /// The rows as drafted, which the advanced editor shows and changes.
    fn drafted_rows(&self, draft: &AccessDraft) -> Vec<OverwriteRow> {
        match &draft.rows {
            Some(rows) => rows.clone(),
            None => draft_set(draft, &self.roles, &self.actor).rows,
        }
    }

    pub fn matrix(&self, draft: &AccessDraft, role_id: Option<&str>) -> AccessMatrix {
        // A role deleted meanwhile falls back to @everyone.
        let role = role_id.and_then(|id| self.role(id));
        let target = role.map(|role| role.id.as_str());
        let rows = self.drafted_rows(draft);
        let private = Self::private(draft);
        let groups: Vec<MatrixGroup> = ACTION_GROUPS
            .iter()
            .filter(|(_, voice_only, _)| self.voice || !voice_only)
            .map(|(id, _, actions)| MatrixGroup {
                id: (*id).to_owned(),
                rows: actions
                    .iter()
                    .filter(|action| self.offered(action, target))
                    .map(|action| MatrixRow {
                        action: (*action).to_owned(),
                        state: state_of(&rows, target, action),
                        lock: self.control_lock(draft, role, action),
                        inherited_allowed: role.map(|role| {
                            let without = with_state(
                                &rows,
                                target,
                                &role.name,
                                action,
                                OverrideState::Inherit,
                            );
                            result_for_role(role, &without, private)
                                .iter()
                                .any(|a| a == action)
                        }),
                        needs_allow_for: role.map_or_else(Vec::new, |role| {
                            self.roles_above_to_allow(draft, &rows, role, action)
                                .iter()
                                .map(|role| role.name.clone())
                                .collect()
                        }),
                    })
                    .collect(),
            })
            .filter(|group| !group.rows.is_empty())
            .collect();
        let shown: Vec<&MatrixRow> = groups.iter().flat_map(|group| &group.rows).collect();
        let hidden_settings = row_for(&rows, target).is_some_and(|row| {
            row.allow
                .iter()
                .chain(&row.deny)
                .any(|a| !shown.iter().any(|row| row.action == *a))
        });
        let clearable = shown
            .iter()
            .any(|row| row.state != OverrideState::Inherit && !row.lock.disabled);
        AccessMatrix {
            role_id: target.map(str::to_owned),
            hidden_settings,
            clearable,
            groups,
        }
    }

    /// One action of one target set by the advanced editor. A locked or blocked state is left.
    pub fn set_override(
        &self,
        draft: &AccessDraft,
        role_id: Option<&str>,
        action: &str,
        state: OverrideState,
    ) -> AccessDraft {
        let role = role_id.and_then(|id| self.role(id));
        if role_id.is_some() && role.is_none() {
            return draft.clone();
        }
        let lock = self.control_lock(draft, role, action);
        if lock.disabled || lock.blocked.contains(&state) || !self.offered(action, role_id) {
            return draft.clone();
        }
        let name = role.map_or("", |role| role.name.as_str());
        let rows = with_state(&self.drafted_rows(draft), role_id, name, action, state);
        self.with_rows(draft, rows)
    }

    /// The draft after the advanced editor made `rows`: the simple page shows what they amount to.
    fn with_rows(&self, draft: &AccessDraft, rows: Vec<OverwriteRow>) -> AccessDraft {
        let detected = detect_editor(&rows, &self.roles, &self.actor);
        AccessDraft {
            preset: detected.preset,
            members_can_attach: detected.preset != ChannelPreset::Normal
                || detected.members_can_attach,
            post_role_ids: detected.post_role_ids,
            view: split_view(&rows).1,
            rows: Some(rows),
            ..draft.clone()
        }
    }

    /// Everything "Clear this role's changes" may set back to inherit.
    pub fn clear_overrides(&self, draft: &AccessDraft, role_id: Option<&str>) -> AccessDraft {
        let matrix = self.matrix(draft, role_id);
        if !matrix.clearable {
            return draft.clone();
        }
        let role = matrix.role_id.as_deref();
        let mut rows = self.drafted_rows(draft);
        for row in matrix.groups.iter().flat_map(|group| &group.rows) {
            if row.state != OverrideState::Inherit && !row.lock.disabled {
                rows = with_state(&rows, role, "", &row.action, OverrideState::Inherit);
            }
        }
        self.with_rows(draft, rows)
    }

    /// "Allow it for them": the roles above get the allow a drafted deny needs.
    pub fn allow_above(&self, draft: &AccessDraft, role_id: &str, action: &str) -> AccessDraft {
        let Some(role) = self.role(role_id) else {
            return draft.clone();
        };
        let mut rows = self.drafted_rows(draft);
        let above = self.roles_above_to_allow(draft, &rows, role, action);
        if above.is_empty() {
            return draft.clone();
        }
        for higher in above {
            rows = with_state(
                &rows,
                Some(&higher.id),
                &higher.name,
                action,
                OverrideState::Allow,
            );
        }
        self.with_rows(draft, rows)
    }

    /// A box of "Roles that can see this channel".
    pub fn set_view(&self, draft: &AccessDraft, role_id: &str, on: bool) -> AccessDraft {
        let Some(role) = self.role(role_id) else {
            return draft.clone();
        };
        let lock = self.control_lock(draft, Some(role), VIEW);
        if !self.view_supported
            || lock.disabled
            || (on && lock.blocked.contains(&OverrideState::Allow))
        {
            return draft.clone();
        }
        let state = if on {
            OverrideState::Allow
        } else {
            OverrideState::Inherit
        };
        let current = draft.rows.as_ref().unwrap_or(&draft.view);
        let next = with_state(current, Some(role_id), &role.name, VIEW, state);
        if draft.rows.is_some() {
            self.with_rows(draft, next)
        } else {
            AccessDraft {
                view: next,
                ..draft.clone()
            }
        }
    }

    /// `hidesFromActor`.
    fn hides_me(&self, rows: &[OverwriteRow], is_private: bool) -> bool {
        if self.actor.best.is_none() || (is_private && self.on_list) {
            return false;
        }
        let mine: Vec<OverrideState> = self
            .actor
            .role_ids
            .iter()
            .map(|id| state_of(rows, Some(id), VIEW))
            .collect();
        if mine.contains(&OverrideState::Allow) {
            return false;
        }
        is_private || mine.contains(&OverrideState::Deny)
    }

    pub fn preview(&self, draft: &AccessDraft) -> AccessPreview {
        let set = draft_set(draft, &self.roles, &self.actor);
        let stored = &draft.base.rows;
        let is_private = Self::private(draft);
        let privacy_changed = is_private != draft.base.is_private;
        let view_changed = !same_rows(&split_view(&set.rows).1, &split_view(stored).1);
        let permissions = permissions_changed(draft, &self.roles, &self.actor);
        let names = |state: OverrideState| -> Vec<String> {
            self.roles
                .iter()
                .filter(|role| state_of(&set.rows, Some(&role.id), VIEW) == state)
                .map(|role| role.name.clone())
                .collect()
        };
        let newly_allowed = self
            .roles
            .iter()
            .filter(|role| {
                state_of(&set.rows, Some(&role.id), VIEW) == OverrideState::Allow
                    && state_of(stored, Some(&role.id), VIEW) != OverrideState::Allow
            })
            .map(|role| role.name.clone())
            .collect();
        let view_rows = draft.rows.as_ref().unwrap_or(&draft.view);
        // An older server has no View to offer.
        let view_roles = self
            .roles
            .iter()
            .filter(|_| self.view_supported)
            .map(|role| {
                let lock = self.control_lock(draft, Some(role), VIEW);
                let checked = state_of(view_rows, Some(&role.id), VIEW) == OverrideState::Allow;
                let locked =
                    lock.disabled || (!checked && lock.blocked.contains(&OverrideState::Allow));
                ViewRole {
                    role_id: role.id.clone(),
                    name: role.name.clone(),
                    checked,
                    locked,
                    reason: lock.reason.filter(|_| locked),
                }
            })
            .collect();
        // Making it private can't lock the saver out: the server adds them to its list.
        let privatizing = !draft.base.is_private && is_private;
        let hides_me = self.view_supported
            && self.can_view
            && !privatizing
            && (privacy_changed || view_changed)
            && self.hides_me(&set.rows, is_private);
        AccessPreview {
            // An older server saves the privacy with the channel, apart from the permissions.
            dirty: permissions || privacy_changed,
            preset: set.preset,
            kept_role_ids: set.kept_role_ids,
            is_private,
            privacy_changed,
            view_changed,
            view_supported: self.view_supported,
            view_allowed: names(OverrideState::Allow),
            view_denied: names(OverrideState::Deny),
            newly_allowed,
            hides_me,
            view_roles,
            kept_on_list: self.kept_on_list.filter(|_| privacy_changed && is_private),
            overwrites: set.rows,
        }
    }
}

/// The stored rows an editor works with: EVERYONE and ROLE rows, roles named from the
/// community's.
pub(crate) fn editor_rows(
    stored: &[wire::ChannelOverwriteDto],
    roles: &[wire::RoleDto],
) -> Vec<OverwriteRow> {
    stored
        .iter()
        .filter(|row| {
            matches!(row.target_type, WireTarget::Everyone)
                || (matches!(row.target_type, WireTarget::Role) && row.role_id.is_some())
        })
        .map(|row| {
            let known = row
                .role_id
                .as_ref()
                .and_then(|id| roles.iter().find(|role| role.id == *id));
            OverwriteRow {
                target: match (&row.target_type, &row.role_id) {
                    (WireTarget::Role, Some(role_id)) => OverwriteTarget::Role {
                        role_id: role_id.clone(),
                        name: known.map_or_else(|| role_id.clone(), |role| role.name.clone()),
                    },
                    _ => OverwriteTarget::Everyone,
                },
                allow: action_names(&row.allow).collect(),
                deny: action_names(&row.deny).collect(),
                role_missing: matches!(row.target_type, WireTarget::Role) && known.is_none(),
            }
        })
        .collect()
}

pub(crate) fn preset_roles(roles: &[wire::RoleDto]) -> Vec<Role> {
    roles
        .iter()
        .map(|role| Role {
            id: role.id.clone(),
            name: role.name.clone(),
            position: role.position,
            actions: action_names(&role.actions).collect(),
        })
        .collect()
}

impl State {
    /// As the loaded capabilities say (a channel they leave out is one this user can't view);
    /// true until they are loaded.
    pub(crate) fn can_view_channel(&self, community_id: &str, channel_id: &str) -> bool {
        self.cache
            .capabilities(&shared::scoped(shared::CAPABILITIES, community_id))
            .is_none_or(|caps| {
                caps.channels
                    .iter()
                    .any(|c| c.channel_id == channel_id && c.view)
            })
    }

    /// Whether every stored row's role is among the community's. A row of one that isn't means
    /// the roles (or the set) are behind: both are read again, once for the same answer (and
    /// again on `retry_access`).
    fn roles_are_known(
        &mut self,
        community_id: &str,
        channel_id: &str,
        unknown: BTreeSet<String>,
    ) -> bool {
        if unknown.is_empty() {
            self.w5b.roles_asked.remove(channel_id);
            return true;
        }
        if self.w5b.roles_asked.get(channel_id) != Some(&unknown) {
            self.w5b.roles_asked.insert(channel_id.to_owned(), unknown);
            self.invalidate(&shared::scoped(keys::ROLES, community_id));
            self.invalidate(&shared::scoped(keys::OVERWRITES, channel_id));
        }
        false
    }

    /// What the editor of `channel_id` knows, and what a draft of it starts from. `None` until
    /// the stored set, the community's roles and this user's standing have arrived.
    pub(crate) fn access_context(&mut self, channel_id: &str) -> Option<(Context, AccessBase)> {
        let community_id = self.community_of_channel(channel_id)?;
        let key = shared::scoped(keys::OVERWRITES, channel_id);
        self.ensure_query(key.clone());
        let me_id = self.me_id().to_owned();
        let me = self.w5b_standing(&community_id, &me_id);
        let roles = self.w5b_community_roles(&community_id)?;
        if !me.known && !me.owner {
            return None;
        }
        let Some(W5bValue::Overwrites(found)) = self.w5b_value(&key) else {
            return None;
        };
        let found = found.clone();
        let unknown: BTreeSet<String> = found
            .overwrites
            .iter()
            .filter(|row| matches!(row.target_type, WireTarget::Role))
            .filter_map(|row| row.role_id.clone())
            .filter(|id| !roles.iter().any(|role| role.id == *id))
            .collect();
        let role_unknown = !self.roles_are_known(&community_id, channel_id, unknown);
        let channel = self
            .cache
            .channels(&shared::scoped(shared::CHANNELS, &community_id))
            .and_then(|channels| channels.iter().find(|c| c.id == channel_id))
            .map(|c| (c.is_private, matches!(c.type_, ChannelType::Voice)));
        let is_private = found
            .is_private
            .or(channel.map(|(private, _)| private))
            .unwrap_or(false);
        let can_view = self.can_view_channel(&community_id, channel_id);
        let preset_roles = preset_roles(&roles);
        let actor = Actor {
            held: (!me.owner).then(|| me.actions.clone()),
            best: (!me.owner).then_some(me.best),
            role_ids: me.role_ids.clone(),
        };
        let rows = editor_rows(&found.overwrites, &roles);
        // Per-member rows aren't editable here: they make the set custom.
        let odd = found.overwrites.len() != rows.len();
        let detected = if odd {
            custom()
        } else {
            detect_editor(&rows, &preset_roles, &actor)
        };
        let overridable: Option<Vec<String>> = (!found.overridable_actions.is_empty())
            .then(|| action_names(&found.overridable_actions).collect());
        let view_supported = overridable
            .as_ref()
            .is_some_and(|list| list.iter().any(|a| a == VIEW));
        let base = AccessBase {
            revision: found.revision.clone(),
            server_private: found.is_private,
            is_private,
            rows,
            detected,
            saved: super::communities::channel_preset(&found.preset),
        };
        let on_list = !is_private || !view_supported || self.on_private_list(channel_id, &me_id);
        Some((
            Context {
                roles: preset_roles,
                actor,
                can_view,
                view_supported,
                overridable,
                voice: channel.is_some_and(|(_, voice)| voice),
                on_list,
                kept_on_list: found.kept_on_list_count.map(|n| n.max(0) as u32),
                role_unknown,
            },
            base,
        ))
    }
}

impl Core {
    /// "Try again" on the editor: the roles and the set are asked for anew.
    pub fn retry_access(&self, channel_id: String) {
        self.write(|state, _| {
            state.w5b.roles_asked.remove(&channel_id);
            if let Some(community_id) = state.community_of_channel(&channel_id) {
                state.invalidate(&shared::scoped(keys::ROLES, &community_id));
                state.invalidate(&shared::scoped(keys::OVERWRITES, &channel_id));
            }
        });
        self.retry_failed();
    }

    /// The rules with what they need to know, and what a draft starts from: for an editor that
    /// applies them itself (the desktop's). `None` as `access_draft`.
    pub fn access_editor(&self, channel_id: String) -> Option<(Context, AccessBase)> {
        self.write(|state, _| state.access_context(&channel_id))
    }

    /// The draft that shows what is stored for this channel. `None` until it can be edited
    /// (`ViewKey::ChannelOverwrites` says when to try again).
    pub fn access_draft(&self, channel_id: String) -> Option<AccessDraft> {
        self.write(|state, _| {
            state
                .access_context(&channel_id)
                .map(|(_, base)| draft_from(&channel_id, base))
        })
    }

    /// The draft moved onto what is stored now: what the user didn't touch follows it.
    pub fn rebase_access_draft(&self, draft: AccessDraft) -> AccessDraft {
        self.write(|state, _| match state.access_context(&draft.channel_id) {
            Some((context, base)) if !context.role_unknown => context.rebase(&draft, base),
            _ => draft,
        })
    }

    fn with_access<T>(&self, channel_id: &str, unknown: T, f: impl FnOnce(&Context) -> T) -> T {
        self.write(|state, _| match state.access_context(channel_id) {
            Some((context, _)) if !context.role_unknown => f(&context),
            _ => unknown,
        })
    }

    /// A stored row names a role that hasn't arrived: the editor says [`ROLE_LOADING`] and
    /// nothing is edited or saved.
    pub fn access_role_loading(&self, channel_id: String) -> bool {
        self.write(|state, _| {
            state
                .access_context(&channel_id)
                .is_some_and(|(context, _)| context.role_unknown)
        })
    }

    /// What the draft amounts to: the set a save writes, who sees the channel, the locks.
    /// `None` while that isn't known (not loaded, or a role still loading): the draft may well
    /// have changes.
    pub fn access_preview(&self, draft: AccessDraft) -> Option<AccessPreview> {
        self.with_access(&draft.channel_id, None, |context| {
            Some(context.preview(&draft))
        })
    }

    /// The advanced editor for one target (`None`: @everyone). `None` as `access_preview`.
    pub fn access_matrix(
        &self,
        draft: AccessDraft,
        role_id: Option<String>,
    ) -> Option<AccessMatrix> {
        self.with_access(&draft.channel_id, None, |context| {
            Some(context.matrix(&draft, role_id.as_deref()))
        })
    }

    pub fn set_access_override(
        &self,
        draft: AccessDraft,
        role_id: Option<String>,
        action: String,
        state: OverrideState,
    ) -> AccessDraft {
        self.with_access(&draft.channel_id, draft.clone(), |context| {
            context.set_override(&draft, role_id.as_deref(), &action, state)
        })
    }

    pub fn clear_access_overrides(
        &self,
        draft: AccessDraft,
        role_id: Option<String>,
    ) -> AccessDraft {
        self.with_access(&draft.channel_id, draft.clone(), |context| {
            context.clear_overrides(&draft, role_id.as_deref())
        })
    }

    pub fn allow_above(&self, draft: AccessDraft, role_id: String, action: String) -> AccessDraft {
        self.with_access(&draft.channel_id, draft.clone(), |context| {
            context.allow_above(&draft, &role_id, &action)
        })
    }

    pub fn set_access_view(&self, draft: AccessDraft, role_id: String, on: bool) -> AccessDraft {
        self.with_access(&draft.channel_id, draft.clone(), |context| {
            context.set_view(&draft, &role_id, on)
        })
    }

    /// Saves the draft: the privacy and the permissions together. A server too old for View
    /// entries takes the privacy with the channel and the permissions as before.
    pub async fn save_channel_access(&self, draft: AccessDraft) -> Result<(), CoreError> {
        let channel_id = draft.channel_id.clone();
        let op = OpKey::new(
            ViewKey::ChannelOverwrites {
                channel_id: channel_id.clone(),
            },
            AdminActionKind::ReplaceOverwrites,
            Some(channel_id.clone()),
        );
        let community = self.read(|state| state.community_of_channel(&channel_id));
        let planned = self.write(|state, _| {
            state.access_context(&channel_id).map(|(context, _)| {
                let preview = context.preview(&draft);
                let permissions = permissions_changed(&draft, &context.roles, &context.actor);
                (preview, permissions, context.role_unknown)
            })
        });
        let mut body = None;
        let mut privacy = None;
        let mut checked = Ok(());
        match planned {
            Some((_, _, true)) => {
                checked = Err(CoreError::Failed {
                    message: ROLE_LOADING.into(),
                });
            }
            None => {
                checked = Err(CoreError::Failed {
                    message: "This channel's permissions aren't loaded yet.".into(),
                });
            }
            Some((preview, permissions, false)) => {
                let view = preview.view_supported;
                if !view && preview.privacy_changed {
                    privacy = Some(wire::UpdateChannelDto {
                        is_private: Some(preview.is_private),
                        name: None,
                        position: None,
                        slowmode_seconds: None,
                    });
                }
                if permissions || (view && preview.privacy_changed) {
                    match super::roles::wire_rows(&preview.overwrites) {
                        Ok(overwrites) => {
                            body = Some(wire::ReplaceChannelOverwritesDto {
                                expected_is_private: draft.base.server_private.filter(|_| view),
                                expected_revision: draft.base.revision.clone(),
                                includes_view: view.then_some(true),
                                is_private: (view && preview.privacy_changed)
                                    .then_some(preview.is_private),
                                overwrites,
                                preset: super::roles::wire_preset(preview.preset),
                            });
                        }
                        Err(error) => checked = Err(error),
                    }
                }
            }
        }
        let mut refresh = vec![shared::scoped(keys::OVERWRITES, &channel_id)];
        if let Some(community_id) = &community {
            refresh.push(shared::scoped(shared::CAPABILITIES, community_id));
            refresh.push(shared::scoped(shared::CHANNELS, community_id));
        }
        let key = shared::scoped(keys::OVERWRITES, &channel_id);
        let session = self.read(|state| state.session_epoch);
        let id = channel_id.clone();
        self.w5b_change(
            &[op],
            "changing channel permissions",
            checked,
            async |services| {
                let refused = |mut error: crate::backend::BackendError| {
                    if error.status == 409 {
                        error.say(ACCESS_CONFLICT.into());
                    }
                    error
                };
                // An older server takes the privacy apart from the permissions: the half that
                // leaves the channel less open goes first.
                let hiding = privacy.as_ref().and_then(|u| u.is_private) == Some(true);
                let (before, after) = if hiding {
                    (privacy, None)
                } else {
                    (None, privacy)
                };
                let half = |mut error: crate::backend::BackendError, said: &str| {
                    let words = match error.words() {
                        why if error.status == 403 && !why.is_empty() => format!("{said} {why}"),
                        _ => said.to_owned(),
                    };
                    error.say(words);
                    error
                };
                let patched = before.is_some();
                if let Some(update) = before {
                    services
                        .backend
                        .channels_controller_update(id.clone(), update)
                        .await
                        .map_err(refused)?;
                }
                let replaced = body.is_some();
                if let Some(body) = body {
                    let saved = services
                        .backend
                        .channel_permissions_controller_replace_overwrites(id.clone(), body)
                        .await
                        .map_err(|error| match patched {
                            true => half(error, SAVED_CHANNEL_NOT_PERMISSIONS),
                            false => refused(error),
                        })?;
                    self.write(|state, now| {
                        if state.session_epoch != session {
                            return;
                        }
                        let value = CacheValue::W5b(W5bValue::Overwrites(saved));
                        state.cache.set(key.clone(), value, now);
                        state.note_direct_update(&key);
                    });
                }
                if let Some(update) = after {
                    services
                        .backend
                        .channels_controller_update(id, update)
                        .await
                        .map_err(|error| match replaced {
                            true => half(error, SAVED_PERMISSIONS_NOT_CHANNEL),
                            false => refused(error),
                        })?;
                }
                Ok(())
            },
            &refresh,
        )
        .await
        .map(|_| ())
    }
}

/// The load state of two reads an editor needs.
pub(crate) fn worst(first: LoadState, second: LoadState) -> LoadState {
    match (first, second) {
        (LoadState::Failed { error }, _) | (_, LoadState::Failed { error }) => {
            LoadState::Failed { error }
        }
        (LoadState::Ready, LoadState::Ready) => LoadState::Ready,
        _ => LoadState::Loading,
    }
}

#[cfg(test)]
mod tests;
