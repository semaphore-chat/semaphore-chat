//! A channel's permissions, after `ChannelPermissionsTab.tsx`: preset cards over the channel's
//! overrides (Normal, Read-only, Announcement; Mods only is not offered yet), who may post in the
//! read-only kinds (roles at or above the user show locked, "Kept automatically"), whether members
//! may attach files, and a stored set no preset makes shown as "Custom" in plain words. Mounts in
//! the Edit Channel dialog's Permissions slot (`ChannelsTab::set_permissions_slot`).
//!
//! The overrides themselves are core's to build (`Core::build_preset`, rank-dependent): this view
//! emits the choice, and reads the roles, the detected preset, what each preset needs and the
//! default posters from `ChannelOverwritesView`. The advanced allow/deny/inherit matrix is later work beyond the web; it goes
//! where `custom_section` draws the summary today.

use super::common::{locked_note, phone};
use super::rules::{
    Card, Outcome, Pending, PresetChoice, card_block, cards, choose_card, failure, kept_roles,
    missing_for, needs, preset_dirty, role_action, running, stored_choice, summarize,
    toggle_poster,
};
use crate::kit::{Alert, Button, Severity, Spinner, Switch, Variant, spacing, text, with_tip};
use crate::panel::common::design_icon;
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{AdminAction, AdminActionKind, ChannelOverwritesView, LoadState};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{CONTROL_MD, RADIUS_FULL, RADIUS_MD};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelOverridesEvent {
    /// The choice changed: the app may answer with `set_kept(Core::build_preset(..).auto_allowed)`
    /// so the locked chips are exactly the roles the set keeps.
    Preview {
        channel_id: String,
        choice: PresetChoice,
    },
    /// "Save permissions": `Core::build_preset(channel, choice)`, then
    /// `Core::replace_channel_overwrites` with its set and `expected_revision`.
    Save {
        channel_id: String,
        choice: PresetChoice,
        /// `OverwritesDraft::expected_revision`: the stored set the choice was made on.
        expected_revision: Option<String>,
    },
    /// "Try again" after the set couldn't be read: `Core::retry_failed`.
    Retry,
}

pub struct ChannelOverrides {
    channel_id: String,
    view: ChannelOverwritesView,
    kept: Option<Vec<String>>,
    choice: Option<PresetChoice>,
    pending: Option<Pending>,
    /// The stored set's revision when the choice first differed from it. `None` (and after a
    /// refusal because the set changed): the one shown when saving.
    based_on: Option<String>,
    /// The last save was refused because the set changed: core's words for it, shown with the
    /// set as it is now while the choice still differs from it.
    conflict: Option<String>,
}

impl EventEmitter<ChannelOverridesEvent> for ChannelOverrides {}

impl ChannelOverrides {
    pub fn new(channel_id: String) -> Self {
        Self {
            channel_id,
            view: ChannelOverwritesView::default(),
            kept: None,
            choice: None,
            pending: None,
            based_on: None,
            conflict: None,
        }
    }

    pub fn channel_id(&self) -> &str {
        &self.channel_id
    }

    /// `Core::channel_overwrites(channel)`, again on `ViewKey::ChannelOverwrites`.
    pub fn set_overwrites(&mut self, view: ChannelOverwritesView, cx: &mut Context<Self>) {
        if let Some(pending) = self.pending.as_mut() {
            match pending.observe(&view.op) {
                Outcome::Waiting => {}
                Outcome::Failed => {
                    // Refused as changed: the set is read again, and the next save is made on
                    // what that shows.
                    if let Some(error) = failure(&view.op, &pending.action)
                        && error.code == "CONFLICT"
                    {
                        self.based_on = None;
                        self.conflict = Some(error.message.clone());
                    }
                    self.pending = None;
                }
                Outcome::Succeeded => {
                    self.pending = None;
                    self.based_on = None;
                    self.conflict = None;
                    self.choice = None;
                    self.kept = None;
                }
            }
        }
        let was = stored_choice(&self.view.detected);
        self.view = view;
        let now = stored_choice(&self.view.detected);
        // A choice still on the stored set follows it; one being edited stays.
        if self.choice.as_ref().is_some_and(|choice| *choice == was) {
            self.choice = None;
        }
        if self.choice.is_none() && self.view.state == LoadState::Ready {
            self.choice = Some(now);
        }
        // Theirs is what was chosen: the refusal is over, and doesn't return with a later edit.
        if self.view.state == LoadState::Ready
            && !self.view.rereading
            && self
                .choice
                .as_ref()
                .is_some_and(|choice| !preset_dirty(choice, &self.stored()))
        {
            self.conflict = None;
        }
        cx.notify();
    }

    /// The choice on screen; `None` before the set is read.
    pub fn choice(&self) -> Option<&PresetChoice> {
        self.choice.as_ref()
    }

    /// `BuiltPreset::auto_allowed_role_ids` for the current choice, from `Preview`.
    pub fn set_kept(&mut self, kept: Option<Vec<String>>, cx: &mut Context<Self>) {
        self.kept = kept;
        cx.notify();
    }

    fn action(&self) -> AdminAction {
        role_action(AdminActionKind::ReplaceOverwrites, Some(&self.channel_id))
    }

    fn busy(&self) -> bool {
        running(&self.view.op, &self.action())
    }

    /// A save was refused as changed and core hasn't read the set again yet: what it holds is
    /// from before, so it isn't shown as theirs and nothing is saved over it.
    fn reading_again(&self) -> bool {
        self.conflict.is_some() && self.view.rereading
    }

    fn stored(&self) -> PresetChoice {
        stored_choice(&self.view.detected)
    }

    fn set_choice(&mut self, choice: PresetChoice, cx: &mut Context<Self>) {
        if self.choice.as_ref() == Some(&choice) {
            return;
        }
        let stored = self.stored();
        if !preset_dirty(self.choice.as_ref().unwrap_or(&stored), &stored) {
            self.based_on = self.view.revision.clone();
        }
        if !self.reading_again() && !preset_dirty(&choice, &stored) {
            self.conflict = None;
        }
        self.choice = Some(choice.clone());
        self.kept = None;
        cx.emit(ChannelOverridesEvent::Preview {
            channel_id: self.channel_id.clone(),
            choice,
        });
        cx.notify();
    }

    pub(crate) fn choose(&mut self, card: Card, cx: &mut Context<Self>) {
        let Some(choice) = self.choice.clone() else {
            return;
        };
        let missing = missing_for(&self.view.preset_access, card);
        if !self.view.editable
            || self.busy()
            || card_block(card, choice.card, &missing).is_some()
            || !card.builds()
        {
            return;
        }
        self.set_choice(
            choose_card(&choice, card, &self.view.default_post_role_ids),
            cx,
        );
    }

    pub(crate) fn toggle_poster(&mut self, role_id: &str, cx: &mut Context<Self>) {
        let Some(choice) = self.choice.clone() else {
            return;
        };
        let pickable = self
            .view
            .roles
            .iter()
            .any(|role| role.id == role_id && role.below_me);
        if !self.view.editable || self.busy() || !pickable {
            return;
        }
        self.set_choice(toggle_poster(&choice, role_id), cx);
    }

    pub(crate) fn set_attach(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(mut choice) = self.choice.clone() else {
            return;
        };
        if !self.view.editable || self.busy() || (!on && !self.can_turn_off_attach()) {
            return;
        }
        choice.members_can_attach = on;
        self.set_choice(choice, cx);
    }

    /// Turning attaching off denies it to @everyone, which needs the permission itself.
    fn can_turn_off_attach(&self) -> bool {
        missing_for(&self.view.preset_access, Card::Normal).is_empty()
    }

    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        let Some(choice) = self.choice.clone() else {
            return;
        };
        if !self.view.editable
            || self.busy()
            || self.reading_again()
            || !preset_dirty(&choice, &self.stored())
        {
            return;
        }
        self.pending = Some(Pending::new(self.action(), &self.view.op));
        self.conflict = None;
        cx.emit(ChannelOverridesEvent::Save {
            channel_id: self.channel_id.clone(),
            choice,
            expected_revision: self.based_on.clone().or_else(|| self.view.revision.clone()),
        });
        cx.notify();
    }

    /// Drops the choice for the stored set, after a refusal.
    pub(crate) fn use_theirs(&mut self, cx: &mut Context<Self>) {
        self.conflict = None;
        self.set_choice(self.stored(), cx);
        self.based_on = None;
    }

    /// The stored set in words: its preset's name where it is one, then each overwrite.
    fn stored_lines(&self) -> Vec<String> {
        if self.view.overwrites.is_empty() {
            return vec!["Normal: everyone can talk".to_owned()];
        }
        let card = self.stored().card;
        let name = (card != Card::Custom).then(|| card.title().to_owned());
        name.into_iter()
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

    fn posters(&self, choice: &PresetChoice, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let kept = kept_roles(
            &self.view.roles,
            &self.view.overwrites,
            choice,
            &self.stored(),
            self.kept.as_deref(),
        );
        let editable = self.view.editable && !self.busy();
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

    /// A stored set no preset makes, in plain words. The advanced matrix replaces this later.
    fn custom_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let lines = summarize(&self.view.overwrites);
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
                text(Variant::Caption, "Pick a preset above to replace them.")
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
        match &self.view.state {
            LoadState::Loading => {
                return root
                    .items_center()
                    .py(spacing(4.))
                    .child(Spinner::new("overrides-loading").size(crate::kit::IconSize::Xl))
                    .into_any_element();
            }
            LoadState::Failed { error } => {
                // The choice stays for when the set can be read.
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
        let stored = self.stored();
        let choice = self.choice.clone().unwrap_or_else(|| stored.clone());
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
        let busy = self.busy();
        let dirty = preset_dirty(&choice, &stored);
        let entity = cx.weak_entity();
        let locked_on = choice.members_can_attach && !self.can_turn_off_attach();
        let attach = (choice.card == Card::Normal).then(|| {
            Switch::new(
                "overrides-attach",
                "Members can attach files",
                choice.members_can_attach,
            )
            .disabled(!self.view.editable || busy || locked_on)
            .on_change(move |on, _, cx| {
                entity.update(cx, |view, cx| view.set_attach(on, cx)).ok();
            })
        });
        let posters = choice.card.has_posters().then(|| self.posters(&choice, cx));
        let custom = (choice.card == Card::Custom).then(|| self.custom_section(cx));
        let reading_again = self.reading_again();
        let conflict = self.conflict.clone().filter(|_| dirty).map(|message| {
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
        let error = failure(&self.view.op, &self.action()).filter(|error| error.code != "CONFLICT");
        let error = error.map(|error| {
            Alert::new(
                "roles-overrides-alert-2",
                Severity::Danger,
                error.message.clone(),
            )
        });
        root.when(!self.view.editable, |root| {
            root.child(locked_note(
                "overrides-locked",
                needs("MANAGE_CHANNEL_PERMISSIONS"),
                cx,
            ))
        })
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
        .children(error)
        .children(conflict)
        .child(
            div().flex().justify_end().child(
                Button::new("overrides-save", "Save permissions")
                    .primary()
                    .loading(busy)
                    .disabled(!dirty || busy || reading_again || !self.view.editable)
                    .on_click(cx.listener(|view, _, _, cx| view.save(cx))),
            ),
        )
        .into_any_element()
    }
}
