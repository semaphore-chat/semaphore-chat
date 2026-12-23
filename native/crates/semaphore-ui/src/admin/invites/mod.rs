//! UA4: instance invites: the list, creating one for some communities (uses, expiry), copying its
//! link and deleting it, after `pages/AdminInvitePage.tsx` and the W5 invites tab.
//!
//! What this user may do comes from core's `InstanceAdminCaps` (`invites_read`, `invites_create`,
//! `invites_delete`): a control it doesn't allow shows disabled with the reason, never hidden. The
//! rows, their status and the changes' progress and failures are core's (`AdminInvitesView::op`);
//! the page only draws them and says what was pressed. Copying is the owner's: the page emits the
//! link and shows "Copied" until another invite is copied.

#[cfg(any(test, feature = "stories"))]
mod fixtures;
#[cfg(feature = "stories")]
mod stories;
#[cfg(test)]
mod tests;

use crate::admin::communities::stat;
use crate::community_settings::common::{
    Confirm, action_icon, empty_line, field_error, list, loading_rows, locked_button, locked_note,
    mono, phone, settings_group, settings_page, settings_row, tone_chip, who,
};
use crate::community_settings::rules::{
    ExpiryPreset, InviteStatus, Outcome, Pending, act, date_label, failure, grouped, invite_status,
    invite_url, needs, parse_expiry, parse_max_uses, running, uses_label,
};
use crate::kit::IconButtonVariant;
use crate::kit::{
    Alert, Button, ButtonSize, Checkbox, Dialog, Pill, SelectField, Severity, TextField, Variant,
    select_state, spacing, text, text_state,
};
use crate::messages::TimeFormat;
use crate::panel::PanelClock;
use crate::panel::common::{design_icon, error_block};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
#[cfg(any(test, feature = "stories"))]
use gpui_kit::component::IndexPath;
use gpui_kit::component::input::InputState;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    AdminAction, AdminActionKind, AdminInvitesView, CommunityRow, InstanceAdminCaps,
    InstanceInviteDraft, InstanceInviteRow, InviteRow, LoadState,
};
use semaphore_design::LoungeIcon;

/// How many of an invite's communities a row names before it says "+N".
const CHIPS_SHOWN: usize = 3;
/// The longest community name a chip draws whole: a chip has no ellipsis of its own, and a
/// community's name runs to 100 characters.
const CHIP_NAME_MAX: usize = 40;
/// The Status filter's choices, matching the chip on a row.
const STATUS_LABELS: [&str; 4] = ["All", "Active", "Expired", "Disabled"];
/// The Usage filter's choices.
const USAGE_LABELS: [&str; 4] = ["All", "Unused", "Partial", "Exhausted"];
/// The height the create dialog's community list scrolls within, so the dialog fits a phone.
const COMMUNITIES_HEIGHT: f32 = 200.;
/// A filter's width: two sit side by side from a phone up.
const FILTER_MIN_WIDTH: f32 = 140.;
const FILTER_MAX_WIDTH: f32 = 220.;

/// Whether an invite passes the two filters, given the labels picked (`"All"` passes everything).
fn passes(invite: &InstanceInviteRow, status: InviteStatus, shown: &str, usage: &str) -> bool {
    let status_ok = match shown {
        "Active" => status == InviteStatus::Active,
        "Expired" => status == InviteStatus::Expired,
        "Disabled" => status == InviteStatus::Disabled,
        _ => true,
    };
    let used_up = invite
        .max_uses
        .is_some_and(|max| max > 0 && invite.uses >= max);
    let usage_ok = match usage {
        "Unused" => invite.uses == 0,
        "Partial" => invite.uses > 0 && !used_up,
        "Exhausted" => invite.uses > 0 && used_up,
        _ => true,
    };
    status_ok && usage_ok
}

/// A community's name as a chip shows it: whole under [`CHIP_NAME_MAX`], else cut with an ellipsis.
fn chip_name(name: &str) -> String {
    match name.char_indices().nth(CHIP_NAME_MAX) {
        Some((end, _)) => format!("{}\u{2026}", &name[..end]),
        None => name.to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum InstanceInvitesEvent {
    /// "Create": `Core::create_instance_invite(draft)`.
    Create(InstanceInviteDraft),
    /// Confirmed: `Core::delete_instance_invite(code)`.
    Delete { code: String },
    /// "Copy link": the owner writes `url` to the clipboard.
    CopyLink { url: String },
    /// The read failed and the user asked again: `Core::retry_failed`.
    Retry,
}

pub struct InstanceInvitesPage {
    caps: InstanceAdminCaps,
    view: AdminInvitesView,
    communities: Vec<CommunityRow>,
    /// Whether `communities` is still being read, or the read failed.
    communities_state: LoadState,
    /// Communities whose roles don't let this user invite to them: the server would refuse.
    refused: Vec<String>,
    /// The filters' labels.
    status_shown: &'static str,
    usage_shown: &'static str,
    status_select: Entity<SelectState<Vec<SharedString>>>,
    usage_select: Entity<SelectState<Vec<SharedString>>>,
    /// The person picked a community in the open dialog: a later list doesn't reset their picks.
    picked_by_hand: bool,
    link_base: String,
    clock: PanelClock,
    time: TimeFormat,
    /// The creates sent, each followed until core records its end.
    pending: Vec<Pending>,
    creating: bool,
    /// "Create" was pressed once: the form's errors show from then on.
    tried: bool,
    max_uses: Entity<InputState>,
    expiry: ExpiryPreset,
    /// "Exact date" is chosen: `expires_on` says when, not `expiry`.
    exact: bool,
    expires_on: Entity<InputState>,
    picked: Vec<String>,
    copied: Option<String>,
    /// The invite whose delete confirm is open.
    deleting: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<InstanceInvitesEvent> for InstanceInvitesPage {}

impl InstanceInvitesPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let max_uses = text_state(window, cx, false);
        let expires_on = text_state(window, cx, false);
        let labels = |labels: &[&'static str]| {
            labels
                .iter()
                .map(|label| SharedString::from(*label))
                .collect::<Vec<_>>()
        };
        let status_select = select_state(labels(&STATUS_LABELS), Some(0), window, cx);
        let usage_select = select_state(labels(&USAGE_LABELS), Some(0), window, cx);
        let chosen = |choices: &[&'static str], picked: &str| {
            choices.iter().copied().find(|label| *label == picked)
        };
        let _subscriptions = vec![
            cx.observe(&max_uses, |_, _, cx| cx.notify()),
            cx.observe(&expires_on, |_, _, cx| cx.notify()),
            cx.subscribe(&status_select, move |page: &mut Self, _, event, cx| {
                let SelectEvent::Confirm(Some(label)) = event else {
                    return;
                };
                if let Some(label) = chosen(&STATUS_LABELS, label) {
                    page.status_shown = label;
                    cx.notify();
                }
            }),
            cx.subscribe(&usage_select, move |page: &mut Self, _, event, cx| {
                let SelectEvent::Confirm(Some(label)) = event else {
                    return;
                };
                if let Some(label) = chosen(&USAGE_LABELS, label) {
                    page.usage_shown = label;
                    cx.notify();
                }
            }),
        ];
        Self {
            caps: InstanceAdminCaps::default(),
            view: AdminInvitesView::default(),
            communities: Vec::new(),
            communities_state: LoadState::Loading,
            picked_by_hand: false,
            link_base: String::new(),
            clock: PanelClock::default(),
            time: TimeFormat::default(),
            pending: Vec::new(),
            creating: false,
            tried: false,
            max_uses,
            expiry: ExpiryPreset::Never,
            exact: false,
            expires_on,
            refused: Vec::new(),
            status_shown: STATUS_LABELS[0],
            usage_shown: USAGE_LABELS[0],
            status_select,
            usage_select,
            picked: Vec::new(),
            copied: None,
            deleting: None,
            _subscriptions,
        }
    }

    /// What this user may do on the instance (`InstancePermissionsView::admin`).
    pub fn set_caps(&mut self, caps: InstanceAdminCaps, cx: &mut Context<Self>) {
        self.caps = caps;
        cx.notify();
    }

    /// `Core::admin_invites()`.
    pub fn set_view(&mut self, view: AdminInvitesView, cx: &mut Context<Self>) {
        let mut created = false;
        self.pending
            .retain_mut(|pending| match pending.observe(&view.op) {
                Outcome::Waiting => true,
                // A refusal stays in the op, where the dialog's form reads it.
                Outcome::Failed => false,
                Outcome::Succeeded => {
                    created |= pending.action.kind == AdminActionKind::CreateInstanceInvite;
                    false
                }
            });
        if created {
            self.creating = false;
        }
        self.view = view;
        cx.notify();
    }

    /// The communities an invite can add people to (`Core::communities()`) and how reading them
    /// went (`Core::load_state(ViewKey::Communities)`).
    pub fn set_communities(
        &mut self,
        communities: Vec<CommunityRow>,
        state: LoadState,
        cx: &mut Context<Self>,
    ) {
        self.communities = communities;
        self.communities_state = state;
        // The list came after the dialog opened: the same default picks, unless they chose.
        if self.creating && !self.picked_by_hand {
            self.picked = self.default_picks();
        }
        cx.notify();
    }

    /// The communities this user may not invite to: they can't be ticked.
    pub fn set_refused(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        self.picked.retain(|picked| !ids.contains(picked));
        self.refused = ids;
        if self.creating && !self.picked_by_hand {
            self.picked = self.default_picks();
        }
        cx.notify();
    }

    /// Still reading the communities, or what this user may do in them: the dialog waits.
    fn communities_loading(&self) -> bool {
        self.communities_state == LoadState::Loading
    }

    /// As the web does: the community named "default" if there is one, otherwise all of them.
    fn default_picks(&self) -> Vec<String> {
        let open = || {
            self.communities
                .iter()
                .filter(|community| !self.refused.contains(&community.id))
        };
        match open().find(|community| community.name.eq_ignore_ascii_case("default")) {
            Some(default) => vec![default.id.clone()],
            None => open().map(|community| community.id.clone()).collect(),
        }
    }

    /// The server the links point at: `https://chat.example.com`.
    pub fn set_link_base(&mut self, link_base: String, cx: &mut Context<Self>) {
        self.link_base = link_base;
        cx.notify();
    }

    /// What expiry is measured from.
    pub fn set_clock(&mut self, clock: PanelClock, cx: &mut Context<Self>) {
        self.clock = clock;
        cx.notify();
    }

    /// The zone dates are written in.
    pub fn set_time(&mut self, time: TimeFormat, cx: &mut Context<Self>) {
        self.time = time;
        cx.notify();
    }

    /// The create dialog open, for stories and tests.
    #[cfg(any(test, feature = "stories"))]
    pub(crate) fn open_create(
        &mut self,
        max_uses: &str,
        expiry: ExpiryPreset,
        tried: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_form(window, cx);
        self.tried = tried;
        self.expiry = expiry;
        self.exact = false;
        let max_uses = max_uses.to_owned();
        self.max_uses
            .update(cx, |field, cx| field.set_value(max_uses, window, cx));
    }

    /// "Exact date" chosen in the open create dialog with `typed` in its field.
    #[cfg(any(test, feature = "stories"))]
    pub(crate) fn type_expiry(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.exact = true;
        let typed = typed.to_owned();
        self.expires_on
            .update(cx, |field, cx| field.set_value(typed, window, cx));
        cx.notify();
    }

    /// The Status and Usage filters set, for stories and tests.
    #[cfg(any(test, feature = "stories"))]
    pub(crate) fn filter(
        &mut self,
        status: &'static str,
        usage: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.status_shown = status;
        self.usage_shown = usage;
        for (select, choices, picked) in [
            (&self.status_select, STATUS_LABELS, status),
            (&self.usage_select, USAGE_LABELS, usage),
        ] {
            let row = choices.iter().position(|label| *label == picked);
            let row = row.map(|row| IndexPath::default().row(row));
            select.update(cx, |select, cx| select.set_selected_index(row, window, cx));
        }
        cx.notify();
    }

    /// Only these communities picked in the open create dialog, for stories and tests.
    #[cfg(any(test, feature = "stories"))]
    pub(crate) fn pick_communities(&mut self, ids: &[&str], cx: &mut Context<Self>) {
        self.picked = ids.iter().map(|id| (*id).to_owned()).collect();
        self.picked_by_hand = true;
        cx.notify();
    }

    /// `code`'s link is on the clipboard: its row says "Copied" until another invite is copied.
    /// The app calls it after it copied the link of an invite it just created.
    pub fn mark_copied(&mut self, code: &str, cx: &mut Context<Self>) {
        self.copied = Some(code.to_owned());
        cx.notify();
    }

    /// The delete confirm of `code` open, for stories.
    #[cfg(feature = "stories")]
    pub(crate) fn open_delete(&mut self, code: &str) {
        self.deleting = Some(code.to_owned());
    }

    fn create_action() -> AdminAction {
        act(AdminActionKind::CreateInstanceInvite, None)
    }

    fn delete_action(code: &str) -> AdminAction {
        act(AdminActionKind::DeleteInstanceInvite, Some(code))
    }

    fn busy_creating(&self) -> bool {
        running(&self.view.op, &Self::create_action())
    }

    /// A change already sent, whose op hasn't caught up: pressing again sends nothing.
    fn sending(&self, action: &AdminAction) -> bool {
        self.pending.iter().any(|pending| pending.action == *action)
    }

    fn open_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.creating = true;
        self.tried = false;
        self.expiry = ExpiryPreset::Never;
        self.exact = false;
        self.max_uses
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.expires_on
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.picked_by_hand = false;
        self.picked = self.default_picks();
        cx.notify();
    }

    pub(crate) fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.caps.invites_create
            || self.busy_creating()
            || self.sending(&Self::create_action())
            || self.communities_loading()
        {
            return;
        }
        self.tried = true;
        let Ok(max_uses) = parse_max_uses(&self.max_uses.read(cx).value()) else {
            cx.notify();
            return;
        };
        let Ok(valid_until_ms) = self.valid_until(cx) else {
            cx.notify();
            return;
        };
        // No community is fine: the person joins the instance only.
        self.pending
            .push(Pending::new(Self::create_action(), &self.view.op));
        cx.emit(InstanceInvitesEvent::Create(InstanceInviteDraft {
            community_ids: self.picked.clone(),
            max_uses,
            valid_until_ms,
        }));
        cx.notify();
    }

    /// When the new invite would stop working, or why the typed date can't be used.
    fn valid_until(&self, cx: &App) -> Result<Option<i64>, String> {
        let now = self.clock.now_ms();
        if self.exact {
            parse_expiry(&self.expires_on.read(cx).value(), &self.time, now).map(Some)
        } else {
            Ok(self.expiry.valid_until(now))
        }
    }

    fn copy(&mut self, code: &str, cx: &mut Context<Self>) {
        let url = invite_url(&self.link_base, code);
        self.copied = Some(code.to_owned());
        cx.emit(InstanceInvitesEvent::CopyLink { url });
        cx.notify();
    }

    fn toggle_community(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        self.picked_by_hand = true;
        if on {
            if !self.picked.iter().any(|picked| picked == id) {
                self.picked.push(id.to_owned());
            }
        } else {
            self.picked.retain(|picked| picked != id);
        }
        cx.notify();
    }

    pub(crate) fn confirm_delete(&mut self, code: &str, cx: &mut Context<Self>) {
        let action = Self::delete_action(code);
        if !self.caps.invites_delete || running(&self.view.op, &action) || self.sending(&action) {
            return;
        }
        self.pending.push(Pending::new(action, &self.view.op));
        self.deleting = None;
        cx.emit(InstanceInvitesEvent::Delete {
            code: code.to_owned(),
        });
        cx.notify();
    }

    /// The invite as the W5 rules know it: its status and uses are `rules`' on this shape.
    fn as_invite(invite: &InstanceInviteRow) -> InviteRow {
        InviteRow {
            code: invite.code.clone(),
            uses: invite.uses,
            max_uses: invite.max_uses,
            valid_until_ms: invite.valid_until_ms,
            disabled: invite.disabled,
            created_at_ms: invite.created_at_ms,
            created_by: None,
            mine: false,
            deletable: false,
        }
    }

    fn community_chips(&self, invite: &InstanceInviteRow, cx: &App) -> Option<Div> {
        let sem = cx.sem();
        (!invite.communities.is_empty()).then(|| {
            let extra = invite.communities.len().saturating_sub(CHIPS_SHOWN);
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(spacing(0.5))
                .child(
                    text(Variant::Caption, "Communities:")
                        .flex_shrink_0()
                        .text_color(sem.role.text_secondary),
                )
                .children(
                    invite
                        .communities
                        .iter()
                        .take(CHIPS_SHOWN)
                        .map(|community| {
                            tone_chip(chip_name(&community.name), crate::kit::PillTone::Accent)
                        }),
                )
                .when(extra > 0, |chips| {
                    chips.child(Pill::new(format!("+{extra}")))
                })
        })
    }

    /// The row's words under the code: uses, expiry, creation and who made it. Each stays whole
    /// and they wrap between themselves, so a line never splits a date in two. On a phone each
    /// takes its own line after the status chip, with no separators: a "·" that wrapped would
    /// start a line.
    fn detail_line(
        &self,
        invite: &InstanceInviteRow,
        leading: Vec<AnyElement>,
        stacked: bool,
        cx: &App,
    ) -> Div {
        let sem = cx.sem();
        let wire = Self::as_invite(invite);
        let mut details = vec![uses_label(&wire)];
        if let Some(until) = invite.valid_until_ms {
            details.push(format!("Expires: {}", date_label(&self.time, until)));
        }
        let created = format!("Created: {}", date_label(&self.time, invite.created_at_ms));
        details.push(match &invite.created_by {
            Some(by) => format!("{created} by {}", who(by)),
            None => created,
        });
        let line = div().w_full().flex();
        let line = if stacked {
            line.flex_col().items_start().gap(spacing(0.5))
        } else {
            line.flex_wrap().items_center().gap(spacing(0.5))
        };
        line.children(leading)
            .children(details.into_iter().enumerate().map(|(index, detail)| {
                let label = if index == 0 || stacked {
                    detail
                } else {
                    format!("\u{b7} {detail}")
                };
                text(Variant::Caption, label)
                    .max_w_full()
                    .truncate()
                    .text_color(sem.role.text_secondary)
            }))
    }

    fn invite_row(
        &self,
        invite: &InstanceInviteRow,
        now: i64,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sem = cx.sem().clone();
        let wire = Self::as_invite(invite);
        let status = invite_status(&wire, now);
        let chip_tone = match status {
            InviteStatus::Active => crate::kit::PillTone::Positive,
            _ => crate::kit::PillTone::Danger,
        };
        let chip_label = status.label();
        let code = invite.code.clone();
        let copy_code = code.clone();
        let delete_code = code.clone();
        let copied = self.copied.as_deref() == Some(code.as_str());
        let action = Self::delete_action(&code);
        let deleting = running(&self.view.op, &action);
        let error = failure(&self.view.op, &action);
        let link = design_icon(LoungeIcon::Link, 20., sem.role.text_secondary);
        let chips = self.community_chips(invite, cx);
        let error = error.map(|error| field_error(error.message.clone(), cx));
        let copy = action_icon(
            format!("admin-invites-copy-{code}"),
            if copied {
                LoungeIcon::Check
            } else {
                LoungeIcon::Copy
            },
            if copied {
                "Copied!".to_owned()
            } else {
                "Copy invite link".to_owned()
            },
            None,
            false,
            Some(IconButtonVariant::Soft),
            cx.listener(move |page, _, _, cx| page.copy(&copy_code, cx)),
        );
        let delete = action_icon(
            format!("admin-invites-delete-{code}"),
            LoungeIcon::Trash2,
            format!("Delete invite {code}"),
            (!self.caps.invites_delete).then(|| needs("Delete instance invites")),
            deleting,
            Some(IconButtonVariant::Danger),
            cx.listener(move |page, _, _, cx| {
                page.deleting = Some(delete_code.clone());
                cx.notify();
            }),
        );
        let entry = settings_row(
            SharedString::from(format!("admin-invites-invite-{code}")),
            format!("Invite {code}"),
            cx,
        );
        if narrow {
            // A phone: the code on top with the actions at that line's end, then the status and
            // the words, so nothing pushes the buttons off the row.
            let chip = tone_chip(chip_label, chip_tone);
            let code_line = mono(code.clone(), cx).flex_1().min_w_0().truncate();
            let line = self.detail_line(invite, vec![chip.into_any_element()], true, cx);
            entry
                .flex_col()
                .items_start()
                .gap(spacing(1.))
                .child(
                    div()
                        .flex()
                        .w_full()
                        .items_center()
                        .gap(spacing(1.))
                        .child(link)
                        .child(code_line)
                        .child(copy)
                        .child(delete),
                )
                .child(line)
                .children(chips)
                .children(error)
                .into_any_element()
        } else {
            let line = self.detail_line(invite, Vec::new(), false, cx);
            let identity = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(spacing(1.))
                .child(mono(code.clone(), cx).max_w_full().min_w_0().truncate())
                .child(tone_chip(chip_label, chip_tone));
            entry
                .child(link)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(identity)
                        .child(line)
                        .children(chips)
                        .children(error),
                )
                .child(copy)
                .child(delete)
                .into_any_element()
        }
    }

    /// The list's four figures, from every row whatever the filters show.
    fn totals(&self, now: i64, cx: &App) -> AnyElement {
        let count = |wanted: InviteStatus| {
            self.view
                .rows
                .iter()
                .filter(|invite| invite_status(&Self::as_invite(invite), now) == wanted)
                .count()
        };
        let uses: u64 = self.view.rows.iter().map(|row| u64::from(row.uses)).sum();
        div()
            .id("admin-invites-totals")
            .test_support()
            .role(Role::Note)
            .aria_label(SharedString::from(format!(
                "{} invites, {} active, {} expired, {} total uses",
                self.view.rows.len(),
                count(InviteStatus::Active),
                count(InviteStatus::Expired),
                uses
            )))
            .flex()
            .flex_wrap()
            .gap(spacing(3.))
            .child(stat(
                grouped(self.view.rows.len() as u64),
                "Total invites",
                cx,
            ))
            .child(stat(
                grouped(count(InviteStatus::Active) as u64),
                "Active",
                cx,
            ))
            .child(stat(
                grouped(count(InviteStatus::Expired) as u64),
                "Expired",
                cx,
            ))
            .child(stat(grouped(uses), "Total uses", cx))
            .into_any_element()
    }

    fn filters(&self) -> Div {
        let filter = |id: &'static str, state, label: &'static str| {
            div()
                .flex_1()
                .min_w(px(FILTER_MIN_WIDTH))
                .max_w(px(FILTER_MAX_WIDTH))
                .child(SelectField::new(id, state, label))
        };
        div()
            .flex()
            .flex_wrap()
            .gap(spacing(1.))
            .child(filter(
                "admin-invites-status",
                &self.status_select,
                "Status",
            ))
            .child(filter("admin-invites-usage", &self.usage_select, "Usage"))
    }

    fn create_dialog(&self, cx: &mut Context<Self>) -> Dialog {
        let sem = cx.sem().clone();
        let busy = self.busy_creating();
        let create_error = failure(&self.view.op, &Self::create_action()).cloned();
        let uses_error = parse_max_uses(&self.max_uses.read(cx).value()).err();
        let uses = TextField::new("admin-invites-max-uses", &self.max_uses, "Max Uses")
            .placeholder("Unlimited")
            .disabled(busy)
            .error(uses_error.is_some())
            .helper(
                uses_error
                    .clone()
                    .unwrap_or_else(|| "Leave empty for unlimited uses".to_owned()),
            );
        let presets =
            div()
                .flex()
                .flex_wrap()
                .gap(spacing(1.))
                .children(ExpiryPreset::ALL.into_iter().map(|preset| {
                    let button = Button::new(
                        SharedString::from(format!("admin-invites-expiry-{}", preset.key())),
                        preset.label(),
                    )
                    .text()
                    .size(ButtonSize::Sm)
                    .disabled(busy)
                    .on_click(cx.listener(move |page, _, _, cx| {
                        page.expiry = preset;
                        page.exact = false;
                        cx.notify();
                    }));
                    if preset == self.expiry && !self.exact {
                        button.primary()
                    } else {
                        button.soft()
                    }
                }));
        let exact_button = {
            let button = Button::new("admin-invites-expiry-exact", "Exact date")
                .text()
                .size(ButtonSize::Sm)
                .disabled(busy)
                .on_click(cx.listener(|page, _, window, cx| {
                    page.exact = true;
                    page.expires_on
                        .update(cx, |field, cx| field.focus(window, cx));
                    cx.notify();
                }));
            if self.exact {
                button.primary()
            } else {
                button.soft()
            }
        };
        let presets = presets.child(exact_button);
        let until = self.valid_until(cx);
        let expiry_error = until.clone().err();
        let exact_field = self.exact.then(|| {
            // An empty field isn't called wrong before "Create" is pressed.
            let shown = self.tried || !self.expires_on.read(cx).value().trim().is_empty();
            let error = expiry_error.clone().filter(|_| shown);
            TextField::new("admin-invites-expires-on", &self.expires_on, "Expires on")
                .placeholder("YYYY-MM-DD HH:MM")
                .disabled(busy)
                .error(error.is_some())
                .helper(error.unwrap_or_else(|| {
                    "Your local time. A date alone lasts to the end of that day.".to_owned()
                }))
        });
        let expires = match until {
            Ok(Some(until)) if self.exact => Some(format!(
                "Expires {} at {}",
                date_label(&self.time, until),
                self.time.clock(until)
            )),
            Ok(Some(until)) => Some(format!("Expires {}", date_label(&self.time, until))),
            Ok(None) => Some("Never expires".to_owned()),
            Err(_) => None,
        };
        let communities: Vec<AnyElement> = self
            .communities
            .iter()
            .map(|community| {
                let id = community.id.clone();
                let toggle = cx.weak_entity();
                let checked = self.picked.iter().any(|picked| picked == &community.id);
                let refused = self.refused.contains(&community.id);
                let checkbox = Checkbox::new(
                    SharedString::from(format!("admin-invites-community-{id}")),
                    community.name.clone(),
                    checked,
                );
                let checkbox = if refused {
                    checkbox.description("You can't invite people to this community")
                } else {
                    checkbox
                };
                checkbox
                    .disabled(busy || refused)
                    .on_change(move |on, _, cx| {
                        toggle
                            .update(cx, |page, cx| page.toggle_community(&id, on, cx))
                            .ok();
                    })
                    .into_any_element()
            })
            .collect();
        let nothing_picked = (!self.communities.is_empty() && self.picked.is_empty()).then(|| {
            text(
                Variant::Caption,
                "No community picked. New people join this instance only.",
            )
            .text_color(sem.role.text_secondary)
        });
        let cancel = cx.weak_entity();
        let close = cx.weak_entity();
        let submit = cx.weak_entity();
        Dialog::new("create-instance-invite-dialog", "Create Instance Invite")
            .width(480.)
            .body(
                div()
                    .pt(spacing(1.))
                    .flex()
                    .flex_col()
                    .gap(spacing(2.))
                    .children(create_error.map(|error| Alert::new("admin-invites-alert", Severity::Danger, error.message)))
                    .child(
                        text(
                            Variant::Body2,
                            "Create a new invite link for users to join your Semaphore Chat instance.",
                        )
                        .text_color(sem.role.text_secondary),
                    )
                    .child(uses)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(spacing(1.))
                            .child(
                                text(Variant::Caption, "Expires after")
                                    .text_color(sem.role.text_secondary),
                            )
                            .child(presets)
                            .children(exact_field)
                            .children(expires.map(|line| {
                                text(Variant::Caption, line).text_color(sem.role.text_secondary)
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(spacing(1.))
                            .child(
                                text(Variant::Body2, "Communities to Auto-Join")
                                    .text_color(sem.role.text),
                            )
                            .child(
                                text(
                                    Variant::Caption,
                                    "New users will automatically join the selected communities",
                                )
                                .text_color(sem.role.text_secondary),
                            )
                            .child(if self.communities_loading() {
                                loading_rows("admin-invites-communities-loading", "Loading your communities", 2)
                            } else if self.communities.is_empty() {
                                let line = match self.communities_state {
                                    LoadState::Failed { .. } => {
                                        "Couldn't load your communities. New people join this instance only."
                                    }
                                    _ => "You're not in any communities yet. New people join this instance only.",
                                };
                                div()
                                    .id("admin-invites-communities-empty")
                                    .test_support()
                                    .child(
                                        text(Variant::Caption, line)
                                            .text_color(sem.role.text_secondary),
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .id("admin-invites-communities")
                                    .max_h(px(COMMUNITIES_HEIGHT))
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .children(communities)
                                    .into_any_element()
                            })
                            .children(nothing_picked.map(|line| {
                                div()
                                    .id("admin-invites-no-community")
                                    .test_support()
                                    .child(line)
                            })),
                    ),
            )
            .action(
                Button::new("admin-invites-create-cancel", "Cancel")
                    .ghost()
                    .disabled(busy)
                    .on_click(move |_, _, cx| {
                        cancel
                            .update(cx, |page, cx| {
                                page.creating = false;
                                cx.notify();
                            })
                            .ok();
                    }),
            )
            .action(
                Button::new("admin-invites-create-submit", "Create Invite")
                    .primary()
                    .loading(busy)
                    .disabled(
                        uses_error.is_some()
                            || expiry_error.is_some()
                            || self.communities_loading(),
                    )
                    .on_click(move |_, _, cx| {
                        submit.update(cx, |page, cx| page.submit(cx)).ok();
                    }),
            )
            .on_close(move |_, cx| {
                close
                    .update(cx, |page, cx| {
                        if !page.busy_creating() {
                            page.creating = false;
                            cx.notify();
                        }
                    })
                    .ok();
            })
    }

    fn delete_dialog(&self, code: &str, cx: &mut Context<Self>) -> Dialog {
        let busy = running(&self.view.op, &Self::delete_action(code));
        let confirm = cx.weak_entity();
        let cancel = cx.weak_entity();
        let delete = code.to_owned();
        Confirm {
            id: "admin-invites-delete",
            title: "Delete Invite",
            message: format!(
                "Delete the invite {code}? Its link stops working at once, and this can't be undone."
            ),
            confirm: "Delete Invite",
            busy,
        }
        .dialog(
            move |_, cx| {
                confirm
                    .update(cx, |page, cx| page.confirm_delete(&delete, cx))
                    .ok();
            },
            move |_, cx| {
                cancel
                    .update(cx, |page, cx| {
                        page.deleting = None;
                        cx.notify();
                    })
                    .ok();
            },
            cx,
        )
    }
}

impl Render for InstanceInvitesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = phone(window);
        let create = locked_button(
            Button::new("admin-invites-create", "Create Invite")
                .primary()
                .start_icon(LoungeIcon::Plus)
                .on_click(cx.listener(|page, _, window, cx| page.open_form(window, cx))),
            "admin-invites-create-locked",
            (!self.caps.invites_create).then(|| needs("Create instance invites")),
            cx,
        );
        let mut shown = 0;
        let listing: AnyElement = match &self.view.state {
            LoadState::Loading => loading_rows("admin-invites-loading", "Loading invites", 3),
            LoadState::Failed { error } => error_block(
                "admin-invites-retry",
                "Failed to load invites",
                error.message.clone(),
                cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(InstanceInvitesEvent::Retry)),
                cx,
            ),
            LoadState::Ready if self.view.rows.is_empty() => {
                empty_line("No invites created yet", cx).into_any_element()
            }
            LoadState::Ready => {
                let now = self.clock.now_ms();
                let invites: Vec<_> = self
                    .view
                    .rows
                    .iter()
                    .filter(|invite| {
                        let status = invite_status(&Self::as_invite(invite), now);
                        passes(invite, status, self.status_shown, self.usage_shown)
                    })
                    .cloned()
                    .collect();
                shown = invites.len();
                let items: Vec<_> = invites
                    .iter()
                    .map(|invite| self.invite_row(invite, now, narrow, cx))
                    .collect();
                let rows: AnyElement = if items.is_empty() {
                    empty_line("No invites match these filters", cx).into_any_element()
                } else {
                    list("admin-invites-list", "Invites")
                        .children(items)
                        .into_any_element()
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(spacing(2.))
                    .child(self.totals(now, cx))
                    .child(self.filters())
                    .child(rows)
                    .into_any_element()
            }
        };
        let title = match self.view.state {
            LoadState::Ready => format!("Invites ({shown})"),
            _ => "Invites".to_owned(),
        };
        let body: AnyElement = if !self.caps.invites_read {
            locked_note("admin-invites-denied", needs("Read instance invites"), cx)
                .into_any_element()
        } else {
            settings_group(title, listing, cx).into_any_element()
        };
        let mut overlays: Vec<AnyElement> = Vec::new();
        if self.creating {
            overlays.push(self.create_dialog(cx).into_any_element());
        }
        if let Some(code) = self.deleting.clone() {
            overlays.push(self.delete_dialog(&code, cx).into_any_element());
        }
        div()
            .relative()
            .size_full()
            .child(settings_page(
                "admin-invites",
                "Instance Invites",
                Some(SharedString::from(
                    "Manage invitation codes that allow new users to register and join your Semaphore Chat instance.",
                )),
                vec![create],
                body,
                window,
                cx,
            ))
            .children(overlays)
    }
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    stories::stories()
}
