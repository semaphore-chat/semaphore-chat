//! The role editor, after `RoleEditor.tsx`: the name (locked on a default role) and the
//! permission matrix in the web's groups, each with a checkbox for the whole group. Actions the
//! user can't grant are off with the reason; actions this build doesn't know show in "Other",
//! read-only, and are kept on save. A role the user can't edit opens read-only, with why.

use super::common::{locked_note, phone};
use super::list::{RolesEvent, RolesPanel};
use super::rules::{
    NameError, OTHER_GROUP, RoleDraftState, Tri, check_role_name, clean_name, edit_block, failure,
    group_label, label_of, matrix_groups, patch_is_empty, permissions_count, role_action, running,
    saved_display, shows_display,
};
use crate::community_settings::common::settings_page;
use crate::kit::{
    Alert, Button, CheckState, Checkbox, ColourField, ColourFieldEvent, IconButton,
    NameColourPreview, Pill, Severity, Switch, TextField, Variant, people_swatches, spacing, text,
    text_state, with_tip,
};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{AdminAction, AdminActionKind, PermissionGroup, RoleDraft, RoleRow};
use semaphore_design::LoungeIcon;
use std::collections::{BTreeSet, HashSet};

const CHANGED_ELSEWHERE: &str = "Someone else changed this role's colour or grouping. Saving again replaces their change with yours.";

pub(crate) struct EditorState {
    pub role_id: Option<String>,
    pub is_default: bool,
    /// Why the user can't edit it: then nothing can change.
    pub read_only: Option<String>,
    /// Filters the permission groups by label or action name.
    pub search: Entity<InputState>,
    pub draft: RoleDraftState,
    pub field: Entity<InputState>,
    /// The name was typed in, or Save pressed: its error may show.
    pub touched: bool,
    pub collapsed: HashSet<String>,
    pub colour: Entity<ColourField>,
    /// The colour and grouping saved now, from a refused save: taken at the next draw.
    pub refused: Option<(Option<String>, Option<bool>)>,
    /// Someone else changed the colour or grouping: said, with what is saved now.
    pub stale: bool,
    /// "Use theirs" answered the refusal: its error is not shown again before the next save.
    answered: bool,
    /// The list's role as it was at a refused save: older than what the draft holds, so not
    /// followed until it reads otherwise.
    behind: Option<RoleDraftState>,
    _colour_subscriptions: [Subscription; 2],
    _search_subscription: Subscription,
    _subscription: Subscription,
}

impl EditorState {
    pub fn new(
        role: Option<&RoleRow>,
        read_only: Option<String>,
        window: &mut Window,
        cx: &mut Context<RolesPanel>,
    ) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx));
        if let Some(role) = role {
            let name = role.name.clone();
            field.update(cx, |field, cx| field.set_value(name, window, cx));
        }
        let search = text_state(window, cx, false);
        let _search_subscription = cx.observe(&search, |_, _, cx| cx.notify());
        let _subscription = cx.subscribe_in(&field, window, |panel, field, event, _, cx| {
            if let InputEvent::Change = event {
                let typed = field.read(cx).value().to_string();
                if let Some(editor) = panel.editor.as_mut() {
                    if editor.draft.name != typed {
                        editor.touched = true;
                    }
                    editor.draft.name = typed;
                }
                cx.notify();
            }
        });
        let draft = role.map_or_else(RoleDraftState::create, RoleDraftState::edit);
        let colour = cx.new(|cx| {
            ColourField::new("role-colour", "Name colour", people_swatches(), window, cx)
                .none_label("No colour")
                .helper("Adjusted where needed so it stays readable on each theme.")
        });
        colour.update(cx, |field, cx| {
            field.set_value(draft.colour.as_deref(), window, cx)
        });
        let _colour_subscriptions = [
            cx.observe(&colour, |_, _, cx| cx.notify()),
            cx.subscribe(&colour, |panel, _, event: &ColourFieldEvent, cx| {
                let ColourFieldEvent::Changed(value) = event;
                if let Some(editor) = panel.editor.as_mut() {
                    editor.draft.colour.clone_from(value);
                }
                cx.notify();
            }),
        ];
        Self {
            role_id: role.map(|role| role.id.clone()),
            is_default: role.is_some_and(|role| role.is_default),
            read_only,
            search,
            draft,
            colour,
            refused: None,
            stale: false,
            answered: false,
            behind: None,
            _colour_subscriptions,
            field,
            touched: false,
            collapsed: HashSet::new(),
            _search_subscription,
            _subscription,
        }
    }
}

impl EditorState {
    /// The change a save of this editor is in `AdminOp::actions`.
    pub fn action(&self) -> AdminAction {
        match &self.role_id {
            None => role_action(AdminActionKind::CreateRole, None),
            Some(id) => role_action(AdminActionKind::UpdateRole, Some(id)),
        }
    }
}

impl RolesPanel {
    fn grantable(&self) -> BTreeSet<String> {
        let read_only = self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.read_only.is_some());
        if read_only {
            BTreeSet::new()
        } else {
            self.view.grantable.iter().cloned().collect()
        }
    }

    fn other_names(&self) -> Vec<String> {
        let own = self.editor.as_ref().and_then(|e| e.role_id.clone());
        self.view
            .roles
            .iter()
            .filter(|role| Some(&role.id) != own.as_ref())
            .map(|role| role.name.clone())
            .collect()
    }

    pub(crate) fn toggle_action(&mut self, action: &str, cx: &mut Context<Self>) {
        let grantable = self.grantable();
        if let Some(editor) = self.editor.as_mut() {
            editor.draft.toggle(action, &grantable);
        }
        cx.notify();
    }

    pub(crate) fn toggle_group(&mut self, actions: &[String], cx: &mut Context<Self>) {
        let grantable = self.grantable();
        if let Some(editor) = self.editor.as_mut() {
            editor.draft.toggle_group(actions, &grantable);
        }
        cx.notify();
    }

    fn toggle_collapsed(&mut self, group: &str, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut()
            && !editor.collapsed.remove(group)
        {
            editor.collapsed.insert(group.to_owned());
        }
        cx.notify();
    }

    /// For stories and tests: types a name as if into the field.
    #[cfg(any(test, feature = "stories"))]
    pub(crate) fn type_name(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            let typed = name.to_owned();
            editor
                .field
                .update(cx, |field, cx| field.set_value(typed, window, cx));
            editor.draft.name = name.to_owned();
            editor.touched = true;
        }
    }

    /// For stories: folds every group but these.
    #[cfg(feature = "stories")]
    pub(crate) fn collapse_all_but(&mut self, open: &[&str], cx: &mut Context<Self>) {
        let ids: Vec<String> = self.catalog.iter().map(|g| g.id.clone()).collect();
        if let Some(editor) = self.editor.as_mut() {
            editor.collapsed = ids
                .into_iter()
                .filter(|id| !open.contains(&id.as_str()))
                .collect();
        }
        cx.notify();
    }

    /// For stories and tests: filters the permission matrix.
    #[cfg(any(test, feature = "stories"))]
    pub(crate) fn search_permissions(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = query.to_owned();
        if let Some(editor) = self.editor.as_mut() {
            editor
                .search
                .update(cx, |field, cx| field.set_value(query, window, cx));
        }
        cx.notify();
    }

    fn shows_display(&self) -> bool {
        let Some(editor) = self.editor.as_ref() else {
            return false;
        };
        match &editor.role_id {
            None => shows_display(None, &self.view.roles),
            Some(id) => self
                .view
                .roles
                .iter()
                .find(|role| role.id == *id)
                .is_some_and(|role| shows_display(Some(role), &self.view.roles)),
        }
    }

    /// The colour field holds something that is not a colour.
    fn colour_invalid(&self, cx: &App) -> bool {
        self.shows_display()
            && self
                .editor
                .as_ref()
                .is_some_and(|editor| editor.colour.read(cx).is_invalid(cx))
    }

    /// The draft as the form reads now: the hex field counts as typed, taken or not.
    fn form_draft(&self, cx: &App) -> Option<RoleDraftState> {
        let editor = self.editor.as_ref()?;
        let mut draft = editor.draft.clone();
        if self.shows_display() {
            draft.colour = editor.colour.read(cx).typed_value(cx);
        }
        Some(draft)
    }

    /// `CoreError::RoleChanged`: the save was refused because the colour or grouping moved, and
    /// these are saved now.
    pub fn role_changed(
        &mut self,
        role_id: &str,
        colour: Option<String>,
        hoist: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = self.editor.as_mut()
            && editor.role_id.as_deref() == Some(role_id)
        {
            editor.refused = Some((colour, hoist));
            cx.notify();
        }
    }

    /// Takes a refused save's values into the open draft.
    fn take_refused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let Some((colour, hoist)) = editor.refused.take() else {
            return;
        };
        if editor.draft.rebase_display(colour.as_deref(), hoist) {
            editor.stale = true;
            editor.behind = self
                .view
                .roles
                .iter()
                .find(|role| Some(&role.id) == editor.role_id.as_ref())
                .map(RoleDraftState::edit);
            self.show_draft_colour(window, cx);
        }
    }

    fn show_draft_colour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_ref() {
            let value = editor.draft.colour.clone();
            editor.colour.clone().update(cx, |field, cx| {
                field.set_value(value.as_deref(), window, cx)
            });
        }
    }

    fn use_theirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            editor.draft.use_saved_display();
            editor.stale = false;
            editor.answered = true;
            let value = editor.draft.colour.clone();
            editor
                .colour
                .clone()
                .update(cx, |field, cx| field.reset(value.as_deref(), window, cx));
        }
        cx.notify();
    }

    pub(crate) fn toggle_hoist(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.as_mut() {
            editor.draft.hoist = !editor.draft.hoist;
        }
        cx.notify();
    }

    /// An editor nothing was changed in follows its role: what it opened on may have been an
    /// old read.
    pub(crate) fn follow_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.take_refused(window, cx);
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let Some(role) = self
            .view
            .roles
            .iter()
            .find(|role| Some(&role.id) == editor.role_id.as_ref())
        else {
            return;
        };
        let fresh = RoleDraftState::edit(role);
        // A refused save's values are newer than the list may be.
        if editor.behind.as_ref() != Some(&fresh) {
            editor.behind = None;
        }
        if editor.stale
            || editor.behind.is_some()
            || editor.draft.is_dirty()
            || (fresh.original_name == editor.draft.original_name
                && fresh.original_actions == editor.draft.original_actions
                && fresh.original_colour == editor.draft.original_colour
                && fresh.original_hoist == editor.draft.original_hoist)
        {
            return;
        }
        let name = fresh.name.clone();
        editor.draft = fresh;
        editor.read_only = edit_block(role);
        editor.is_default = role.is_default;
        editor
            .field
            .clone()
            .update(cx, |field, cx| field.set_value(name, window, cx));
        self.show_draft_colour(window, cx);
    }

    /// Save pressed.
    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        let others = self.other_names();
        let colour_invalid = self.colour_invalid(cx);
        let form = self.form_draft(cx);
        let (Some(editor), Some(form)) = (self.editor.as_mut(), form) else {
            return;
        };
        if editor.read_only.is_some() || colour_invalid {
            return;
        }
        editor.touched = true;
        editor.draft = form;
        if editor
            .draft
            .problem(others.iter().map(String::as_str))
            .is_some()
            || !editor.draft.is_dirty()
        {
            cx.notify();
            return;
        }
        editor.stale = false;
        editor.answered = false;
        let draft = editor.draft.clone();
        let role_id = editor.role_id.clone();
        let is_default = editor.is_default;
        let action = editor.action();
        match role_id {
            None => self.send(
                action,
                RolesEvent::Create {
                    draft: RoleDraft {
                        name: clean_name(&draft.name).to_owned(),
                        actions: draft.actions.iter().cloned().collect(),
                        colour: draft.colour.clone(),
                        hoist: draft.hoist,
                    },
                },
                cx,
            ),
            Some(role_id) => {
                let mut patch = draft.changes();
                if is_default {
                    // A default role's name can't change; the field is locked anyway.
                    patch.name = None;
                }
                if patch_is_empty(&patch) {
                    return;
                }
                self.send(action, RolesEvent::Update { role_id, patch }, cx)
            }
        }
    }

    fn group_view(
        &self,
        shown: &ShownGroup,
        searching: bool,
        grantable: &BTreeSet<String>,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sem = cx.sem().clone();
        let editor = self.editor.as_ref().expect("editing");
        let draft = &editor.draft;
        let group = &shown.group;
        let other = group.id == OTHER_GROUP;
        // The group's own state and count, whatever the search narrows the rows to: "All of X"
        // and "2/9" speak for the whole group.
        let state = draft.group_state(&shown.full);
        let on = shown
            .full
            .iter()
            .filter(|a| draft.actions.contains(*a))
            .count();
        let any_grantable = !other && shown.full.iter().any(|a| grantable.contains(a));
        let collapsed = editor.collapsed.contains(&group.id);
        let group_id = group.id.clone();
        let actions = shown.full.clone();
        let label = group_label(&group.id);
        let header = div()
            .flex()
            .items_center()
            .gap(spacing(1.))
            // While a search narrows the rows, a whole-group checkbox would say one thing and
            // toggle another: it comes back with the full list.
            .when(!searching, |header| {
                header.child(
                    Checkbox::new(
                        SharedString::from(format!("role-group-{group_id}")),
                        format!("All of {label}"),
                        state == Tri::All,
                    )
                    .state(match state {
                        Tri::None => CheckState::Unchecked,
                        Tri::Some => CheckState::Indeterminate,
                        Tri::All => CheckState::Checked,
                    })
                    .disabled(busy || !any_grantable)
                    .label_hidden()
                    .on_toggle({
                        let entity = cx.weak_entity();
                        move |_, _, cx| {
                            entity
                                .update(cx, |panel, cx| panel.toggle_group(&actions, cx))
                                .ok();
                        }
                    }),
                )
            })
            .child(
                text(Variant::Subtitle2, label.clone())
                    .text_color(sem.role.text)
                    .min_w_0(),
            )
            .child(if on > 0 {
                super::common::tone_chip(
                    format!("{on}/{}", shown.full.len()),
                    crate::kit::PillTone::Accent,
                )
            } else {
                Pill::new(format!("{on}/{}", shown.full.len()))
            })
            .child(div().flex_1())
            .child(
                IconButton::new(
                    SharedString::from(format!("role-group-toggle-{group_id}")),
                    if collapsed {
                        LoungeIcon::ChevronDown
                    } else {
                        LoungeIcon::ChevronUp
                    },
                    if collapsed {
                        format!("Show {label}")
                    } else {
                        format!("Hide {label}")
                    },
                )
                .small()
                .on_click(
                    cx.listener(move |panel, _, _, cx| panel.toggle_collapsed(&group_id, cx)),
                ),
            );
        let rows = (!collapsed).then(|| {
            div()
                .flex()
                .flex_col()
                .children(group.actions.iter().map(|action| {
                    let checked = draft.actions.contains(action);
                    let reason = if other {
                        Some(
                            "This app doesn't know this permission: it is kept as it is".to_owned(),
                        )
                    } else if editor.read_only.is_some() {
                        Some("Read-only".to_owned())
                    } else if !grantable.contains(action) {
                        Some("You don't have this permission, so you can't grant it".to_owned())
                    } else {
                        None
                    };
                    let disabled = reason.is_some() || busy;
                    let target = action.clone();
                    let entity = cx.weak_entity();
                    let mut switch = Switch::new(
                        SharedString::from(format!("role-action-{action}")),
                        label_of(action),
                        checked,
                    )
                    .disabled(disabled)
                    .on_change(move |_, _, cx| {
                        if !disabled {
                            entity
                                .update(cx, |panel, cx| panel.toggle_action(&target, cx))
                                .ok();
                        }
                    });
                    if super::rules::action_label(action).is_some() {
                        switch = switch.description(action.clone());
                    }
                    let switch: AnyElement = match &reason {
                        Some(reason) if editor.read_only.is_none() => with_tip(
                            div()
                                .id(SharedString::from(format!("role-action-{action}-locked")))
                                .min_w_0(),
                            reason.clone(),
                        )
                        .test_support()
                        .child(switch)
                        .into_any_element(),
                        _ => switch.into_any_element(),
                    };
                    switch
                }))
        });
        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(1.))
            .child(header)
            .children(rows);
        body.into_any_element()
    }

    pub(super) fn editor_view(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let editor = self.editor.as_ref().expect("editing");
        let others = self.other_names();
        let busy = running(&self.view.op, &editor.action());
        let error = failure(&self.view.op, &editor.action()).cloned();
        let read_only = editor.read_only.clone();
        let draft = &editor.draft;
        let title = match (&draft.original_name, &read_only) {
            (None, _) => "Create New Role".to_owned(),
            (Some(name), Some(_)) => format!("Role: {name}"),
            (Some(name), None) => format!("Edit Role: {name}"),
        };
        let name_error = check_role_name(&draft.name, others.iter().map(String::as_str))
            .err()
            .filter(|_| editor.touched && read_only.is_none() && !editor.is_default);
        let helper = if editor.is_default {
            "Default role name cannot be changed".to_owned()
        } else if let Some(error) = name_error {
            error.message().to_owned()
        } else {
            format!(
                "Enter a descriptive name for this role ({} of 50)",
                clean_name(&draft.name).chars().count()
            )
        };
        let mut name = TextField::new("role-name", &editor.field, "Role Name")
            .required(true)
            .helper(helper)
            .error(name_error.is_some())
            .disabled(busy || read_only.is_some() || editor.is_default);
        if name_error == Some(NameError::Taken) {
            name = name.error(true);
        }
        let grantable = self.grantable();
        let groups = matrix_groups(&self.catalog, &draft.actions);
        let ungrantable = read_only.is_none()
            && groups
                .iter()
                .filter(|g| g.id != OTHER_GROUP)
                .flat_map(|g| g.actions.iter())
                .any(|a| !grantable.contains(a));
        let query = editor.search.read(cx).value().trim().to_lowercase();
        let shown = search_groups(groups, &query);
        let problem = draft.problem(others.iter().map(String::as_str));
        let can_save = read_only.is_none()
            && problem.is_none()
            && self.form_draft(cx).is_some_and(|form| form.is_dirty())
            && !busy
            && !self.colour_invalid(cx);
        let save_label = if draft.is_new() {
            "Create Role"
        } else {
            "Update Role"
        };
        let narrow = phone(window);
        let buttons = |suffix: &'static str, cx: &mut Context<Self>| {
            div()
                .flex()
                .gap(spacing(1.))
                .child(
                    Button::new(
                        SharedString::from(format!("role-editor-cancel{suffix}")),
                        if read_only.is_some() {
                            "Back"
                        } else {
                            "Cancel"
                        },
                    )
                    .soft()
                    .disabled(busy)
                    .on_click(cx.listener(|panel, _, _, cx| panel.close_editor(cx))),
                )
                .when(read_only.is_none(), |row| {
                    row.child(
                        Button::new(
                            SharedString::from(format!("role-editor-save{suffix}")),
                            save_label,
                        )
                        .primary()
                        .start_icon(LoungeIcon::Save)
                        .loading(busy)
                        .disabled(!can_save)
                        .on_click(cx.listener(|panel, _, _, cx| panel.save(cx))),
                    )
                })
        };
        let top_buttons = buttons("", cx);
        let bottom_buttons = buttons("-bottom", cx);
        let group_views: Vec<AnyElement> = shown
            .iter()
            .map(|group| {
                self.group_view(
                    group,
                    !query.is_empty(),
                    &grantable,
                    busy || read_only.is_some(),
                    cx,
                )
            })
            .collect();
        let count = draft.actions.len();
        let search = TextField::new(
            "role-permission-search",
            &editor.search,
            "Search permissions",
        )
        .placeholder("Messages, SPEAK, roles\u{2026}")
        .start_icon(LoungeIcon::Search);
        let display = self.shows_display().then(|| {
            let locked = busy || read_only.is_some();
            let colour = editor.colour.clone();
            colour.update(cx, |field, cx| field.set_disabled(locked, cx));
            let name = draft.name.trim();
            let name = if name.is_empty() { "New role" } else { name };
            let entity = cx.weak_entity();
            div()
                .flex()
                .flex_col()
                .gap(spacing(1.))
                .min_w_0()
                .child(text(Variant::H6, "Appearance").text_color(sem.role.text))
                .child(colour)
                .child(NameColourPreview::new(
                    name.to_owned(),
                    draft.colour.clone(),
                ))
                .child(
                    Switch::new(
                        "role-hoist",
                        "Show members separately in the member list",
                        draft.hoist,
                    )
                    .disabled(locked)
                    .on_change(move |_, _, cx| {
                        if !locked {
                            entity.update(cx, |panel, cx| panel.toggle_hoist(cx)).ok();
                        }
                    }),
                )
        });
        let stale = editor.stale.then(|| {
            let entity = cx.weak_entity();
            Alert::new(
                "roles-editor-stale",
                Severity::Danger,
                format!(
                    "{CHANGED_ELSEWHERE} {}",
                    saved_display(draft.original_colour.as_deref(), draft.original_hoist)
                ),
            )
            .action("Use theirs", move |window, cx| {
                entity
                    .update(cx, |panel, cx| panel.use_theirs(window, cx))
                    .ok();
            })
        });
        // The refusal is what the stale notice says: not the server's words as well.
        let error = error.filter(|_| !editor.stale && !editor.answered);
        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .children(stale)
            .children(error.map(|error| Alert::new("roles-editor-alert-1", Severity::Danger, error.line().to_owned())))
            .children(read_only.clone().map(|reason| {
                Alert::new("roles-editor-alert-2", 
                    Severity::Info,
                    format!("You can't change this role. {reason}."),
                )
            }))
            .when(editor.is_default && read_only.is_none(), |body| {
                body.child(Alert::new("roles-editor-alert-3", 
                    Severity::Info,
                    "You are editing a default role. You can modify permissions but cannot change the role name.",
                ))
            })
            .child(name)
            .children(display)
            .child(text(Variant::H6, "Permissions").text_color(sem.role.text))
            .child(search)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        text(Variant::Body2, format!("Selected: {}", permissions_count(count)))
                            .text_color(sem.role.text_secondary),
                    )
                    .child(if count > 0 {
                        super::common::tone_chip(
                            format!("{count} selected"),
                            crate::kit::PillTone::Accent,
                        )
                    } else {
                        Pill::new("0 selected")
                    }),
            )
            .when(count == 0 && read_only.is_none(), |body| {
                body.child(Alert::new("roles-editor-alert-4", 
                    Severity::Warning,
                    "Role must have at least one permission",
                ))
            })
            .when(ungrantable, |body| {
                body.child(locked_note(
                    "role-editor-ungrantable",
                    "Permissions you don't have are off: you can only grant what you hold.",
                    cx,
                ))
            })
            .child(
                div()
                    .id("role-matrix")
                    .test_support()
                    .flex()
                    .flex_col()
                    .gap(spacing(2.))
                    .when(shown.is_empty(), |matrix| {
                        matrix.child(
                            text(Variant::Body2, "No permission matches that search.")
                                .text_color(sem.role.text_secondary),
                        )
                    })
                    .children(group_views),
            )
            .child(div().h(px(1.)).bg(sem.role.hairline))
            .child(
                div()
                    .flex()
                    .when(narrow, |f| f.flex_col().items_start())
                    .when(!narrow, |f| f.items_center().justify_between())
                    .gap(spacing(1.))
                    .child(
                        text(
                            Variant::Body2,
                            if read_only.is_some() {
                                "Only someone ranked above this role can change it."
                            } else if draft.is_new() {
                                "Role will be available for assignment after creation"
                            } else {
                                "Changes will take effect immediately"
                            },
                        )
                        .text_color(sem.role.text_secondary),
                    )
                    .child(bottom_buttons),
            );
        settings_page(
            "role-editor",
            title,
            None,
            vec![top_buttons.into_any_element()],
            body,
            window,
            cx,
        )
    }
}

/// A permission group as the editor draws it: the rows a search leaves, and the whole group they
/// come from (its checkbox, state and count are the whole group's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ShownGroup {
    pub group: PermissionGroup,
    pub full: Vec<String>,
}

/// The groups a search leaves: a group whose name matches keeps every row, else the rows whose
/// name or key matches. An empty query leaves everything. Pure.
pub(super) fn search_groups(groups: Vec<PermissionGroup>, query: &str) -> Vec<ShownGroup> {
    let query = query.trim().to_lowercase();
    groups
        .into_iter()
        .filter_map(|group| {
            let full = group.actions.clone();
            if query.is_empty() {
                return Some(ShownGroup { group, full });
            }
            let label = group_label(&group.id).to_lowercase();
            let actions: Vec<String> = group
                .actions
                .iter()
                .filter(|action| {
                    label.contains(&query)
                        || label_of(action).to_lowercase().contains(&query)
                        || action.to_lowercase().contains(&query)
                })
                .cloned()
                .collect();
            (!actions.is_empty()).then_some(ShownGroup {
                group: PermissionGroup {
                    id: group.id,
                    actions,
                },
                full,
            })
        })
        .collect()
}
