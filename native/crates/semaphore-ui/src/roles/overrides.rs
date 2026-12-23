//! A channel's permissions, after `ChannelPermissionsPanel.tsx`: Private, the roles that can see
//! a private channel, preset cards over the channel's overrides (Normal, Read-only,
//! Announcement), who may post in the read-only kinds (roles at or above the user show locked,
//! "Kept automatically"), whether members may attach files, a stored set no preset makes shown as
//! "Custom" in plain words, and the advanced allow/inherit/deny editor (`matrix.rs`). Mounts in
//! the Edit Channel dialog's Permissions slot (`ChannelsTab::set_permissions_slot`).
//!
//! The rules are core's (`commands::overwrites`): this view edits an `AccessDraft` with them and
//! emits it to be saved. A server older than View entries gets the presets and Private only, and
//! the view says so.

use super::common::{Observed, locked_note, phone};
use super::rules::{
    Card, Outcome, Pending, PresetChoice, audience_text, card_block, cards, choose_card, failure,
    kept_roles, list_kept, lock_text, missing_for, name_list, needs, role_action, running,
    stored_choice, summarize, toggle_poster,
};
use crate::kit::{
    Alert, Button, Checkbox, ListRow, Severity, Spinner, Switch, Variant, spacing, text, with_tip,
};
use crate::panel::common::design_icon;
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::select::SelectState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::commands::overwrites::{
    ACCESS_CONFLICT_NOTHING_LEFT, Context as Rules, ROLE_LOADING, SAVED_CHANNEL_NOT_PERMISSIONS,
    SAVED_PERMISSIONS_NOT_CHANNEL, draft_from,
};
use semaphore_core::model::{
    AccessBase, AccessDraft, AccessPreview, AdminAction, AdminActionKind, ChannelOverwritesView,
    LoadState,
};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{CONTROL_MD, RADIUS_FULL, RADIUS_MD};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelOverridesEvent {
    /// "Save permissions": `Core::save_channel_access(draft)`.
    Save { draft: Box<AccessDraft> },
    /// "Try again" after the set couldn't be read: `Core::retry_failed`.
    Retry,
}

/// The target choice of the advanced editor and what it was built from.
pub(super) struct TargetSelect {
    pub(super) labels: Vec<SharedString>,
    pub(super) role_ids: Vec<Option<String>>,
    pub(super) state: Entity<SelectState<Vec<SharedString>>>,
    pub(super) _changed: Subscription,
}

pub struct ChannelOverrides {
    channel_id: String,
    view: ChannelOverwritesView,
    /// The rules, and the stored state they were read with; `None` until both are loaded.
    pub(super) access: Option<(Rules, AccessBase)>,
    pub(super) draft: Option<AccessDraft>,
    pub(super) advanced: bool,
    /// The advanced editor's target; `None` is @everyone.
    pub(super) target: Option<String>,
    pub(super) select: Option<TargetSelect>,
    pending: Option<Pending>,
    /// The last save was refused because the set changed: core's words for it, shown with the
    /// set as it is now while the draft still differs from it.
    conflict: Option<String>,
    /// The last save only half landed: the draft moves onto what is stored now.
    half_saved: bool,
}

impl EventEmitter<ChannelOverridesEvent> for ChannelOverrides {}

impl ChannelOverrides {
    pub fn new(channel_id: String) -> Self {
        Self {
            channel_id,
            view: ChannelOverwritesView::default(),
            access: None,
            draft: None,
            advanced: false,
            target: None,
            select: None,
            pending: None,
            conflict: None,
            half_saved: false,
        }
    }

    pub fn channel_id(&self) -> &str {
        &self.channel_id
    }

    /// `Core::channel_overwrites(channel)` and `Core::access_editor(channel)`, again on
    /// `ViewKey::ChannelOverwrites`.
    pub fn set_overwrites(
        &mut self,
        view: ChannelOverwritesView,
        access: Option<(Rules, AccessBase)>,
        cx: &mut Context<Self>,
    ) {
        if let Some(pending) = self.pending.as_mut() {
            match pending.observe(&view.op) {
                Outcome::Waiting => {}
                Outcome::Failed => {
                    // Refused as changed: the set is read again, and the draft moves onto it.
                    if let Some(error) = failure(&view.op, &pending.action) {
                        if error.code == "CONFLICT" {
                            self.conflict = Some(error.message.clone());
                        }
                        self.half_saved =
                            [SAVED_CHANNEL_NOT_PERMISSIONS, SAVED_PERMISSIONS_NOT_CHANNEL]
                                .iter()
                                .any(|said| error.message.starts_with(said));
                    }
                    self.pending = None;
                }
                Outcome::Succeeded => {
                    self.pending = None;
                    self.conflict = None;
                    self.half_saved = false;
                    self.draft = None;
                }
            }
        }
        self.view = view;
        if let Some((rules, base)) = access.as_ref().filter(|(rules, _)| rules.role_unknown) {
            // Shown as loading; the draft waits as it is.
            self.access = Some((rules.clone(), base.clone()));
        } else if let Some((rules, base)) = access {
            let next = match self.draft.take() {
                // Untouched: it follows what is stored.
                Some(draft) if rules.preview(&draft).dirty => {
                    if (self.conflict.is_some() || self.half_saved)
                        && !self.view.rereading
                        && draft.base != base
                    {
                        rules.rebase(&draft, base.clone())
                    } else {
                        draft
                    }
                }
                _ => draft_from(&self.channel_id, base.clone()),
            };
            self.draft = Some(next);
            self.access = Some((rules, base));
        } else {
            // It can't be edited just now; the draft is kept for when it can.
            self.access = None;
        }
        cx.notify();
    }

    /// The draft on screen; `None` before the set is read.
    pub fn draft(&self) -> Option<&AccessDraft> {
        self.draft.as_ref()
    }

    pub(super) fn action(&self) -> AdminAction {
        role_action(AdminActionKind::ReplaceOverwrites, Some(&self.channel_id))
    }

    pub(super) fn busy(&self) -> bool {
        running(&self.view.op, &self.action())
    }

    /// Whether a control may change the draft now.
    pub(super) fn editable(&self) -> bool {
        self.view.editable && !self.busy()
    }

    /// A save was refused as changed and core hasn't read the set again yet: what it holds is
    /// from before, so it isn't shown as theirs and nothing is saved over it.
    fn reading_again(&self) -> bool {
        self.conflict.is_some() && self.view.rereading
    }

    fn role_loading(&self) -> bool {
        self.access
            .as_ref()
            .is_some_and(|(rules, _)| rules.role_unknown)
    }

    /// What the alert about another admin's save says.
    pub(super) fn conflict_message(&self) -> Option<String> {
        let message = self.conflict.clone()?;
        let nothing_left = !self.reading_again() && !self.preview()?.dirty;
        Some(if nothing_left {
            ACCESS_CONFLICT_NOTHING_LEFT.to_owned()
        } else {
            message
        })
    }

    pub(super) fn preview(&self) -> Option<AccessPreview> {
        let (rules, _) = self
            .access
            .as_ref()
            .filter(|(rules, _)| !rules.role_unknown)?;
        Some(rules.preview(self.draft.as_ref()?))
    }

    /// Changes the draft with the rules.
    pub(super) fn edit(
        &mut self,
        change: impl FnOnce(&Rules, &AccessDraft) -> AccessDraft,
        cx: &mut Context<Self>,
    ) {
        if !self.editable() {
            return;
        }
        let (Some((rules, _)), Some(draft)) = (&self.access, &self.draft) else {
            return;
        };
        let next = change(rules, draft);
        if !self.reading_again() && !rules.preview(&next).dirty {
            self.conflict = None;
        }
        self.draft = Some(next);
        cx.notify();
    }

    /// The simple page's choice, as the preset helpers read it.
    fn choice(&self) -> Option<PresetChoice> {
        let draft = self.draft.as_ref()?;
        Some(PresetChoice {
            card: Card::of(draft.preset),
            post_role_ids: draft.post_role_ids.clone(),
            members_can_attach: draft.members_can_attach,
        })
    }

    fn stored(&self) -> PresetChoice {
        self.draft.as_ref().map_or_else(
            || stored_choice(&self.view.detected),
            |draft| stored_choice(&draft.base.detected),
        )
    }

    /// A choice on the simple page replaces what the advanced editor made.
    fn set_choice(&mut self, choice: PresetChoice, cx: &mut Context<Self>) {
        if self.choice().as_ref() == Some(&choice) {
            return;
        }
        self.edit(
            |_, draft| AccessDraft {
                preset: choice.card.preset(),
                post_role_ids: choice.post_role_ids,
                members_can_attach: choice.members_can_attach,
                rows: None,
                ..draft.clone()
            },
            cx,
        );
    }

    pub(crate) fn choose(&mut self, card: Card, cx: &mut Context<Self>) {
        let Some(choice) = self.choice() else {
            return;
        };
        let missing = missing_for(&self.view.preset_access, card);
        if card_block(card, choice.card, &missing).is_some() || !card.builds() {
            return;
        }
        self.set_choice(
            choose_card(&choice, card, &self.view.default_post_role_ids),
            cx,
        );
    }

    pub(crate) fn toggle_poster(&mut self, role_id: &str, cx: &mut Context<Self>) {
        let Some(choice) = self.choice() else {
            return;
        };
        let pickable = self
            .view
            .roles
            .iter()
            .any(|role| role.id == role_id && role.below_me);
        if !pickable {
            return;
        }
        self.set_choice(toggle_poster(&choice, role_id), cx);
    }

    pub(crate) fn set_attach(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(mut choice) = self.choice() else {
            return;
        };
        if !on && !self.can_turn_off_attach() {
            return;
        }
        choice.members_can_attach = on;
        self.set_choice(choice, cx);
    }

    /// Turning attaching off denies it to @everyone, which needs the permission itself.
    fn can_turn_off_attach(&self) -> bool {
        missing_for(&self.view.preset_access, Card::Normal).is_empty()
    }

    pub(crate) fn set_private(&mut self, on: bool, cx: &mut Context<Self>) {
        self.edit(
            |_, draft| AccessDraft {
                is_private: (on != draft.base.is_private).then_some(on),
                ..draft.clone()
            },
            cx,
        );
    }

    pub(crate) fn set_view_role(&mut self, role_id: &str, on: bool, cx: &mut Context<Self>) {
        self.edit(|rules, draft| rules.set_view(draft, role_id, on), cx);
    }

    pub(crate) fn open_advanced(&mut self, on: bool, cx: &mut Context<Self>) {
        self.advanced = on;
        cx.notify();
    }

    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self.preview() else {
            return;
        };
        if !self.editable() || self.reading_again() || !preview.dirty || preview.hides_me {
            return;
        }
        let Some(draft) = self.draft.clone() else {
            return;
        };
        self.pending = Some(Pending::new(self.action(), &self.view.op));
        self.conflict = None;
        self.half_saved = false;
        cx.emit(ChannelOverridesEvent::Save {
            draft: Box::new(draft),
        });
        cx.notify();
    }

    /// Drops the draft for the stored set, after a refusal.
    pub(crate) fn use_theirs(&mut self, cx: &mut Context<Self>) {
        self.conflict = None;
        self.half_saved = false;
        if let Some((_, base)) = &self.access {
            self.draft = Some(draft_from(&self.channel_id, base.clone()));
        }
        cx.notify();
    }

    /// The stored set in words: its preset's name where it is one, then each overwrite.
    fn stored_lines(&self) -> Vec<String> {
        let private = self
            .access
            .as_ref()
            .is_some_and(|(_, base)| base.is_private)
            .then(|| "Private".to_owned());
        if self.view.overwrites.is_empty() {
            return private
                .into_iter()
                .chain(["Normal: everyone can talk".to_owned()])
                .collect();
        }
        let card = stored_choice(&self.view.detected).card;
        let name = (card != Card::Custom).then(|| card.title().to_owned());
        private
            .into_iter()
            .chain(name)
            .chain(summarize(&self.view.overwrites))
            .collect()
    }

    fn card_view(&self, card: Card, choice: &PresetChoice, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let block = card_block(
            card,
            choice.card,
            &missing_for(&self.view.preset_access, card),
        );
        let locked = if !self.view.editable {
            Some(needs("MANAGE_CHANNEL_PERMISSIONS"))
        } else {
            block.clone()
        };
        let selected = choice.card == card;
        let disabled = locked.is_some() && !selected;
        let icon = match card {
            Card::Normal => LoungeIcon::Hash,
            Card::ReadOnly => LoungeIcon::Eye,
            Card::Announcement => LoungeIcon::Megaphone,
            Card::ModsOnly => LoungeIcon::Shield,
            Card::Custom => LoungeIcon::SlidersHorizontal,
        };
        let border = if selected {
            sem.role.accent
        } else {
            sem.role.hairline
        };
        let element = div()
            .id(SharedString::from(format!("preset-{}", card.key())))
            .test_support()
            .role(Role::RadioButton)
            .aria_label(card.title())
            .flex()
            .items_start()
            .gap(spacing(1.5))
            .p(spacing(1.5))
            .rounded(px(RADIUS_MD))
            .border_2()
            .border_color(border)
            .when(selected, |c| c.bg(sem.role.accent.opacity(0.08)))
            .when(disabled, |c| c.opacity(0.55))
            .when(!disabled && !selected, |c| {
                c.cursor_pointer()
                    .hover(|s| s.bg(sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER)))
            })
            .child(design_icon(
                icon,
                22.,
                if selected {
                    sem.role.accent
                } else {
                    sem.role.text_secondary
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        text(Variant::Subtitle2, card.title())
                            .font_weight(FontWeight(600.))
                            .text_color(sem.role.text),
                    )
                    .child(
                        text(Variant::Caption, card.description())
                            .text_color(sem.role.text_secondary),
                    )
                    .when_some(
                        block.filter(|_| card != Card::ModsOnly && !selected),
                        |c, reason| {
                            c.child(
                                text(Variant::Caption, reason)
                                    .text_color(sem.role.text_secondary)
                                    .italic(),
                            )
                        },
                    ),
            )
            .when(!disabled, |c| {
                c.on_click(cx.listener(move |view, _, _, cx| view.choose(card, cx)))
            });
        match locked.filter(|_| disabled) {
            Some(reason) => with_tip(element, reason).into_any_element(),
            None => element.into_any_element(),
        }
    }

    fn posters(
        &self,
        choice: &PresetChoice,
        preview: &AccessPreview,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sem = cx.sem().clone();
        let kept = kept_roles(
            &self.view.roles,
            &self.view.overwrites,
            choice,
            &self.stored(),
            Some(&preview.kept_role_ids),
        );
        let editable = self.editable();
        // Without the permission, only who posts shows, unpressable.
        let chips: Vec<AnyElement> = self
            .view
            .roles
            .iter()
            .filter(|role| {
                if self.view.editable {
                    role.below_me || kept.contains(&role.id)
                } else {
                    choice.post_role_ids.contains(&role.id) || kept.contains(&role.id)
                }
            })
            .map(|role| {
                let on = choice.post_role_ids.contains(&role.id);
                let base = div()
                    .id(SharedString::from(format!("poster-{}", role.id)))
                    .test_support()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(CONTROL_MD))
                    .max_w_full()
                    .min_w_0()
                    .px(spacing(1.5))
                    .rounded(px(RADIUS_FULL))
                    .border_1();
                if role.below_me || !self.view.editable {
                    let id = role.id.clone();
                    base.role(Role::Button)
                        .aria_label(role.name.clone())
                        .border_color(if on {
                            sem.role.accent
                        } else {
                            sem.role.hairline
                        })
                        .when(on, |c| {
                            c.bg(sem.role.accent.opacity(0.12)).child(design_icon(
                                LoungeIcon::Check,
                                16.,
                                sem.role.accent,
                            ))
                        })
                        .when(editable, |c| {
                            c.cursor_pointer()
                                .hover(|s| {
                                    s.bg(sem
                                        .role
                                        .text
                                        .opacity(semaphore_design::lounge::STATE_HOVER))
                                })
                                .on_click(
                                    cx.listener(move |view, _, _, cx| view.toggle_poster(&id, cx)),
                                )
                        })
                        .when(!editable, |c| c.opacity(0.6))
                        .child(
                            text(Variant::Body2, role.name.clone())
                                .truncate()
                                .min_w_0()
                                .text_color(if on { sem.role.accent } else { sem.role.text }),
                        )
                        .into_any_element()
                } else {
                    with_tip(
                        base.role(Role::Note)
                            .aria_label(format!("{} (kept automatically)", role.name))
                            .border_color(sem.role.hairline)
                            .bg(sem.role.fill)
                            .child(design_icon(LoungeIcon::Lock, 14., sem.role.text_secondary))
                            .child(
                                text(Variant::Body2, role.name.clone())
                                    .truncate()
                                    .min_w_0()
                                    .text_color(sem.role.text_secondary),
                            ),
                        "Kept automatically: this role ranks at or above yours",
                    )
                    .into_any_element()
                }
            })
            .collect();
        let none = chips.is_empty();
        div()
            .flex()
            .flex_col()
            .gap(spacing(1.))
            .child(text(Variant::Subtitle2, "Roles that can post").text_color(sem.role.text))
            .child(
                div()
                    .id("posters")
                    .test_support()
                    .flex()
                    .flex_wrap()
                    .gap(spacing(1.))
                    .children(chips),
            )
            .when(none, |c| {
                c.child(
                    text(Variant::Caption, "No roles below yours to choose from.")
                        .text_color(sem.role.text_secondary),
                )
            })
            .when(!kept.is_empty() && self.view.editable, |c| {
                c.child(
                    text(
                        Variant::Caption,
                        "Locked roles rank at or above yours and keep what they have.",
                    )
                    .text_color(sem.role.text_secondary),
                )
            })
            .into_any_element()
    }

    /// A set no preset makes, in plain words.
    fn custom_section(&self, preview: &AccessPreview, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let lines = summarize(&preview.overwrites);
        div()
            .id("overrides-custom")
            .test_support()
            .flex()
            .flex_col()
            .gap(spacing(1.))
            .child(
                text(Variant::Subtitle2, "This channel has custom permissions")
                    .text_color(sem.role.text),
            )
            .children(lines.into_iter().map(|line| {
                text(Variant::Body2, line)
                    .text_color(sem.role.text)
                    .min_w_0()
            }))
            .child(
                text(
                    Variant::Caption,
                    if preview.view_supported {
                        "Choosing a preset above replaces these, except who can see the channel."
                    } else {
                        "Choosing a preset above replaces these."
                    },
                )
                .text_color(sem.role.text_secondary),
            )
            .into_any_element()
    }
}

impl ChannelOverrides {
    fn privacy(&self, preview: &AccessPreview, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.weak_entity();
        Switch::new("overrides-private", "Private channel", preview.is_private)
            .description(if preview.view_supported {
                "Only people you add and roles you choose can see it."
            } else {
                "Only members you add can see it."
            })
            .disabled(!self.editable())
            .on_change(move |on, _, cx| {
                entity.update(cx, |view, cx| view.set_private(on, cx)).ok();
            })
            .into_any_element()
    }

    /// Who will see the channel once saved, or sees it now where that is restricted.
    pub(super) fn audience(
        &self,
        preview: &AccessPreview,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sem = cx.sem().clone();
        let words = audience_text(
            &preview.view_allowed,
            &preview.view_denied,
            preview.is_private,
        );
        if preview.privacy_changed || preview.view_changed {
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
            return Some(
                Alert::new("overrides-audience", Severity::Warning, line).into_any_element(),
            );
        }
        let restricted = preview.is_private
            || !preview.view_denied.is_empty()
            || !preview.view_allowed.is_empty();
        (preview.view_supported && restricted).then(|| {
            div()
                .id("overrides-audience-now")
                .test_support()
                .child(text(Variant::Body2, words).text_color(sem.role.text_secondary))
                .into_any_element()
        })
    }

    fn view_roles(&self, preview: &AccessPreview, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let editable = self.editable();
        let boxes: Vec<AnyElement> = preview
            .view_roles
            .iter()
            .map(|role| {
                let entity = cx.weak_entity();
                let id = role.role_id.clone();
                let mut checkbox = Checkbox::new(
                    SharedString::from(format!("view-role-{}", role.role_id)),
                    role.name.clone(),
                    role.checked,
                )
                .disabled(!editable || role.locked)
                .on_change(move |on, _, cx| {
                    entity
                        .update(cx, |view, cx| view.set_view_role(&id, on, cx))
                        .ok();
                });
                if let Some(reason) = role.reason {
                    checkbox = checkbox.description(lock_text(reason, "READ_CHANNEL"));
                }
                checkbox.into_any_element()
            })
            .collect();
        div()
            .id("view-roles")
            .test_support()
            .flex()
            .flex_col()
            .gap(spacing(1.))
            .child(
                text(Variant::Subtitle2, "Roles that can see this channel")
                    .text_color(sem.role.text),
            )
            .children(boxes)
            .child(
                text(
                    Variant::Caption,
                    "Add single people in Private channels. A role you choose can read everything already posted.",
                )
                .text_color(sem.role.text_secondary),
            )
            .into_any_element()
    }
}

impl Render for ChannelOverrides {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let narrow = phone(window);
        let root = div()
            .id("channel-overrides")
            .test_support()
            .role(Role::Region)
            .aria_label("Channel permissions")
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(2.5))
            .pt(spacing(1.));
        let loading = |root: Observed| {
            root.items_center()
                .py(spacing(4.))
                .child(Spinner::new("overrides-loading").size(crate::kit::IconSize::Xl))
                .into_any_element()
        };
        match &self.view.state {
            LoadState::Loading => return loading(root),
            LoadState::Failed { error } => {
                // The draft stays for when the set can be read.
                let entity = cx.weak_entity();
                return root
                    .child(
                        Alert::new(
                            "roles-overrides-alert-1",
                            Severity::Danger,
                            format!(
                                "Couldn't load this channel's permissions: {}",
                                error.message
                            ),
                        )
                        .action("Try again", move |_, cx| {
                            entity
                                .update(cx, |_, cx| cx.emit(ChannelOverridesEvent::Retry))
                                .ok();
                        }),
                    )
                    .into_any_element();
            }
            LoadState::Ready => {}
        }
        if self.role_loading() {
            let entity = cx.weak_entity();
            return root
                .child(
                    Alert::new("overrides-role-loading", Severity::Info, ROLE_LOADING).action(
                        "Try again",
                        move |_, cx| {
                            entity
                                .update(cx, |_, cx| cx.emit(ChannelOverridesEvent::Retry))
                                .ok();
                        },
                    ),
                )
                .into_any_element();
        }
        let (Some(preview), Some(choice)) = (self.preview(), self.choice()) else {
            return loading(root);
        };
        let busy = self.busy();
        let reading_again = self.reading_again();
        // Said even when theirs already has everything that was changed here.
        let conflict = self.conflict_message().map(|message| {
            if reading_again {
                return Alert::new("roles-overrides-conflict", Severity::Danger, message);
            }
            let entity = cx.weak_entity();
            Alert::new(
                "roles-overrides-conflict",
                Severity::Danger,
                format!("{message}\nNow saved:\n{}", self.stored_lines().join("\n")),
            )
            .action("Use theirs", move |_, cx| {
                entity.update(cx, |view, cx| view.use_theirs(cx)).ok();
            })
        });
        // A refusal for a changed set is the alert above.
        let error = failure(&self.view.op, &self.action())
            .filter(|error| error.code != "CONFLICT")
            .map(|error| {
                Alert::new(
                    "roles-overrides-alert-2",
                    Severity::Danger,
                    error.message.clone(),
                )
            });
        let hides = preview.hides_me.then(|| {
            Alert::new(
                "overrides-hides-me",
                Severity::Danger,
                "You wouldn't be able to see this channel any more. Keep a role of yours allowed to view it.",
            )
        });
        let save = div().flex().justify_end().child(
            Button::new("overrides-save", "Save permissions")
                .primary()
                .loading(busy)
                .disabled(
                    !preview.dirty
                        || preview.hides_me
                        || busy
                        || reading_again
                        || !self.view.editable,
                )
                .on_click(cx.listener(|view, _, _, cx| view.save(cx))),
        );
        let locked = (!self.view.editable)
            .then(|| locked_note("overrides-locked", needs("MANAGE_CHANNEL_PERMISSIONS"), cx));

        if self.advanced {
            let matrix = self.matrix_section(&preview, window, cx);
            return root
                .children(locked)
                .child(matrix)
                .children(hides)
                .children(error)
                .children(conflict)
                .child(save)
                .into_any_element();
        }

        let privacy = self.privacy(&preview, cx);
        let older = (!preview.view_supported).then(|| {
            locked_note(
                "overrides-old-server",
                "Update the server to choose which roles can see this channel.",
                cx,
            )
        });
        let audience = self.audience(&preview, cx);
        let view_roles =
            (preview.view_supported && preview.is_private).then(|| self.view_roles(&preview, cx));
        let stored = self.stored();
        let card_views: Vec<AnyElement> = cards(stored.card, choice.card)
            .into_iter()
            .map(|card| self.card_view(card, &choice, cx))
            .collect();
        let grid = div()
            .id("presets")
            .test_support()
            .role(Role::RadioGroup)
            .aria_label("Channel permission preset")
            .grid()
            .grid_cols(if narrow { 1 } else { 2 })
            .gap(spacing(1.))
            .children(card_views);
        let entity = cx.weak_entity();
        let locked_on = choice.members_can_attach && !self.can_turn_off_attach();
        let attach = (choice.card == Card::Normal).then(|| {
            Switch::new(
                "overrides-attach",
                "Members can attach files",
                choice.members_can_attach,
            )
            .disabled(!self.editable() || locked_on)
            .on_change(move |on, _, cx| {
                entity.update(cx, |view, cx| view.set_attach(on, cx)).ok();
            })
        });
        let posters = choice
            .card
            .has_posters()
            .then(|| self.posters(&choice, &preview, cx));
        let custom = (choice.card == Card::Custom).then(|| self.custom_section(&preview, cx));
        let denies_view = !preview.view_denied.is_empty();
        let advanced_entity = cx.weak_entity();
        let advanced = ListRow::new("overrides-advanced", "Advanced permissions")
            .secondary(if choice.card == Card::Custom || denies_view {
                "Custom"
            } else {
                "Same as the preset"
            })
            .chevron(true)
            .on_click(move |_, cx| {
                advanced_entity
                    .update(cx, |view, cx| view.open_advanced(true, cx))
                    .ok();
            });
        root.children(locked)
            .child(privacy)
            .children(older)
            .children(audience)
            .children(view_roles)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(spacing(1.))
                    .child(text(Variant::Subtitle2, "Channel type").text_color(sem.role.text))
                    .child(grid),
            )
            .children(custom)
            .children(posters)
            .children(attach)
            .child(advanced)
            .children(hides)
            .children(error)
            .children(conflict)
            .child(save)
            .into_any_element()
    }
}
