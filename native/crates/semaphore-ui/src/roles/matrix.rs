//! The advanced permissions of the channel editor (`AdvancedPermissions.tsx`): deny, inherit or
//! allow each action, for @everyone or one role at a time, so it fits the dialog and a phone.
//! What the user may not change is disabled with why (core's `controlLock`); actions this screen
//! doesn't list stay in the rows. The draft and its Save are the editor's.

use super::overrides::{ChannelOverrides, TargetSelect};
use super::rules::{
    action_group_label, channel_action_description, channel_action_label, lock_text, name_list,
};
use crate::kit::{
    Alert, Button, SelectField, Severity, TriState, TriStateValue, Variant, select_state, spacing,
    text,
};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::commands::overwrites::{VIEW, target_of};
use semaphore_core::model::{AccessPreview, MatrixRow, OverrideState};

/// Who the save keeps allowed, for one role or several.
pub(crate) fn kept_for(names: &[String]) -> String {
    let rank = if names.len() == 1 { "ranks" } else { "rank" };
    format!(
        "Kept for {}, which {rank} at or above yours.",
        names.join(", ")
    )
}

fn tri(state: OverrideState) -> TriStateValue {
    match state {
        OverrideState::Allow => TriStateValue::Allow,
        OverrideState::Inherit => TriStateValue::Inherit,
        OverrideState::Deny => TriStateValue::Deny,
    }
}

fn state(value: TriStateValue) -> OverrideState {
    match value {
        TriStateValue::Allow => OverrideState::Allow,
        TriStateValue::Inherit => OverrideState::Inherit,
        TriStateValue::Deny => OverrideState::Deny,
    }
}

impl ChannelOverrides {
    pub(crate) fn set_target(&mut self, role_id: Option<String>, cx: &mut Context<Self>) {
        self.target = role_id;
        cx.notify();
    }

    pub(crate) fn set_override(&mut self, action: &str, to: OverrideState, cx: &mut Context<Self>) {
        let target = self.target.clone();
        self.edit(
            |rules, draft| rules.set_override(draft, target.as_deref(), action, to),
            cx,
        );
    }

    pub(crate) fn clear_target(&mut self, cx: &mut Context<Self>) {
        let target = self.target.clone();
        self.edit(
            |rules, draft| rules.clear_overrides(draft, target.as_deref()),
            cx,
        );
    }

    pub(crate) fn allow_for_above(&mut self, action: &str, cx: &mut Context<Self>) {
        if let Some(role_id) = self.target.clone() {
            self.edit(
                |rules, draft| rules.allow_above(draft, &role_id, action),
                cx,
            );
        }
    }

    /// "@everyone" and the roles by rank, "(custom)" where the draft has something for them.
    fn targets(&self, preview: &AccessPreview) -> (Vec<SharedString>, Vec<Option<String>>) {
        let rows = self
            .draft
            .as_ref()
            .and_then(|draft| draft.rows.as_ref())
            .unwrap_or(&preview.overwrites);
        let mut roles = self
            .access
            .as_ref()
            .map(|(rules, _)| rules.roles.clone())
            .unwrap_or_default();
        roles.sort_by(|a, b| (a.position, &a.name).cmp(&(b.position, &b.name)));
        std::iter::once((None, "@everyone".to_owned()))
            .chain(roles.into_iter().map(|role| (Some(role.id), role.name)))
            .map(|(id, name)| {
                let custom = rows.iter().any(|row| target_of(row) == id.as_deref());
                let label = if custom {
                    format!("{name} (custom)")
                } else {
                    name
                };
                (SharedString::from(label), id)
            })
            .unzip()
    }

    /// The select over `targets`, rebuilt when they or the chosen one change.
    fn target_select(
        &mut self,
        preview: &AccessPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SelectField {
        let (labels, role_ids) = self.targets(preview);
        // A role deleted meanwhile falls back to @everyone.
        if !role_ids.contains(&self.target) {
            self.target = None;
        }
        let chosen = role_ids.iter().position(|id| *id == self.target);
        let stale = self.select.as_ref().is_none_or(|select| {
            select.labels != labels
                || select.state.read(cx).selected_index(cx).map(|i| i.row) != chosen
        });
        if stale {
            let state = select_state(labels.clone(), chosen, window, cx);
            let changed = cx.subscribe(
                &state,
                |view, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                    let SelectEvent::Confirm(Some(label)) = event else {
                        return;
                    };
                    let found = view.select.as_ref().and_then(|select| {
                        let at = select.labels.iter().position(|l| l == label)?;
                        select.role_ids.get(at).cloned()
                    });
                    if let Some(role_id) = found {
                        view.set_target(role_id, cx);
                    }
                },
            );
            self.select = Some(TargetSelect {
                labels,
                role_ids,
                state,
                _changed: changed,
            });
        }
        let select = self.select.as_ref().expect("built above");
        SelectField::new("matrix-target", &select.state, "Permissions for")
    }

    fn matrix_row(
        &self,
        row: MatrixRow,
        role_name: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sem = cx.sem().clone();
        let entity = cx.weak_entity();
        let action = row.action.clone();
        // A new control per target, so a reason asked for on one role doesn't show on the next.
        let id = SharedString::from(format!(
            "matrix-{}-{}",
            self.target.as_deref().unwrap_or("everyone"),
            row.action
        ));
        let mut control = TriState::new(id, channel_action_label(&row.action), tri(row.state))
            .description(channel_action_description(&row.action))
            .disabled(!self.editable() || row.lock.disabled)
            .blocked(&row.lock.blocked.iter().map(|s| tri(*s)).collect::<Vec<_>>())
            .on_change(move |value, _, cx| {
                entity
                    .update(cx, |view, cx| view.set_override(&action, state(value), cx))
                    .ok();
            });
        if let Some(allowed) = row.inherited_allowed {
            control = control.hint(if allowed {
                "Inherit: allowed"
            } else {
                "Inherit: not allowed"
            });
        }
        if let Some(reason) = row.lock.reason {
            control = control.reason(lock_text(reason, &row.action));
        }
        let warning = (!row.needs_allow_for.is_empty()).then(|| {
            let entity = cx.weak_entity();
            let action = row.action.clone();
            Alert::new(
                SharedString::from(format!("matrix-above-{}", row.action)),
                Severity::Warning,
                format!(
                    "People ranked at or above you who also have {} would lose this, so the save would be refused. It can be allowed for {} too.",
                    role_name.unwrap_or_default(),
                    name_list(&row.needs_allow_for)
                ),
            )
            .action("Allow it for them", move |_, cx| {
                entity
                    .update(cx, |view, cx| view.allow_for_above(&action, cx))
                    .ok();
            })
        });
        div()
            .flex()
            .flex_col()
            .gap(spacing(1.))
            .text_color(sem.role.text)
            .child(control)
            .children(warning)
            .into_any_element()
    }

    pub(super) fn matrix_section(
        &mut self,
        preview: &AccessPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sem = cx.sem().clone();
        let select = self.target_select(preview, window, cx);
        let (Some((rules, _)), Some(draft)) = (&self.access, &self.draft) else {
            return div().into_any_element();
        };
        let matrix = rules.matrix(draft, self.target.as_deref());
        let role_name = matrix.role_id.as_ref().and_then(|id| {
            rules
                .roles
                .iter()
                .find(|role| role.id == *id)
                .map(|role| role.name.clone())
        });
        let kept: Vec<String> = rules
            .roles
            .iter()
            .filter(|role| preview.kept_role_ids.contains(&role.id))
            .map(|role| role.name.clone())
            .collect();
        let has_view = matrix
            .groups
            .iter()
            .flat_map(|group| &group.rows)
            .any(|row| row.action == VIEW);
        let mut audience = self.audience(preview, cx);
        let mut groups = Vec::new();
        for group in matrix.groups {
            let general = group.id == "general";
            let rows: Vec<AnyElement> = group
                .rows
                .into_iter()
                .map(|row| self.matrix_row(row, role_name.as_deref(), cx))
                .collect();
            groups.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(spacing(1.5))
                    .child(
                        text(Variant::Subtitle2, action_group_label(&group.id))
                            .text_color(sem.role.text_secondary),
                    )
                    .children(rows)
                    .into_any_element(),
            );
            if general {
                groups.extend(audience.take());
            }
        }
        if !has_view {
            groups.extend(audience.take());
        }
        let everyone = self.target.is_none();
        let caption = |words: String| {
            text(Variant::Body2, words)
                .text_color(sem.role.text_secondary)
                .min_w_0()
        };
        let back = cx.weak_entity();
        let clear = cx.weak_entity();
        div()
            .id("matrix")
            .test_support()
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .child(
                div().flex().child(
                    Button::new("matrix-back", "Back")
                        .ghost()
                        .on_click(move |_, _, cx| {
                            back.update(cx, |view, cx| view.open_advanced(false, cx))
                                .ok();
                        }),
                ),
            )
            .child(select)
            .when(everyone, |root| {
                root.child(caption(if preview.view_supported {
                    "Inherit uses each person's roles. To hide this channel from everyone, turn on Private.".into()
                } else {
                    "Inherit uses each person's roles.".into()
                }))
            })
            .children(groups)
            .when(matrix.hidden_settings, |root| {
                let who = if everyone { "@everyone" } else { "This role" };
                root.child(
                    div()
                        .id("matrix-hidden")
                        .test_support()
                        .child(caption(format!("{who} also has settings this app can't show."))),
                )
            })
            .when(!kept.is_empty(), |root| {
                root.child(caption(kept_for(&kept)))
            })
            .child(
                div().flex().child(
                    Button::new(
                        "matrix-clear",
                        if everyone {
                            "Clear @everyone's changes"
                        } else {
                            "Clear this role's changes"
                        },
                    )
                    .disabled(!self.editable() || !matrix.clearable)
                    .on_click(move |_, _, cx| {
                        clear.update(cx, |view, cx| view.clear_target(cx)).ok();
                    }),
                ),
            )
            .into_any_element()
    }
}
