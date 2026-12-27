//! "Add friend" in the Friends page: a user search on this user's instance with each match's
//! state, and the requests still waiting for an answer. The search is the web's
//! `UserSearchAutocomplete` model (`PickerModel`): 300 ms after typing stops, results for any
//! other query dropped.

use super::panel::{empty_state, person_row, request_date};
use super::{AddFriendEvent, AddFriendForm, FriendsEvent};
use crate::dms::names::user_name;
use crate::dms::picker::{DEBOUNCE, Found, PickerModel};
use crate::kit::{
    Alert, Button, ControlSize, FieldShape, Icon, IconButton, IconButtonVariant, Severity, Spinner,
    TextField, Variant, spacing, text,
};
use crate::panel::common::is_phone;
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::friends::{ADD_IDLE, tie_with};
use semaphore_core::model::{ErrorView, FriendsView, FriendshipState, UserView};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{ICON_SM, RADIUS_FULL};

/// Where the last request to one user got to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AddOutcome {
    #[default]
    Idle,
    Sending,
    /// The server took it: the match says "Request sent" from now on, before the friends are
    /// read again.
    Sent,
    Failed(ErrorView),
}

/// `FRIENDLY_409_MESSAGES`: the server's conflict messages, said as the web says them.
pub fn friendly_error(error: &ErrorView) -> String {
    match error.message.as_str() {
        "Already friends with this user" => "You are already friends with this user.".to_owned(),
        "Friend request already sent" => {
            "You have already sent a friend request to this user.".to_owned()
        }
        // Either of them blocked the other (`sendFriendRequest`'s 403).
        "Cannot send friend request to this user" => {
            "You can't send this person a friend request.".to_owned()
        }
        "" => "Failed to send friend request".to_owned(),
        message => message.to_owned(),
    }
}

/// Where this user stands with someone the search found: what their row offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchState {
    /// "Send request".
    None,
    /// A request is on its way.
    Sending,
    Friends,
    /// "Request sent". No friendship id yet while the server took it but the requests are
    /// still to be read again.
    RequestSent {
        friendship_id: Option<String>,
    },
    /// This user blocked them: "Blocked" and Unblock, busy while unblocking.
    Blocked {
        busy: bool,
    },
    /// They asked first: "Accept".
    RequestReceived {
        friendship_id: String,
    },
}

/// What `user_id`'s row offers, from the blocked list, the friends and requests
/// (`relationshipMap`), then a request the server took (`sent`, until the requests are read again)
/// and one on its way (`sending`).
pub fn match_state(view: &FriendsView, user_id: &str, sending: bool, sent: bool) -> MatchState {
    if let Some(tie) = tie_with(view, user_id) {
        if tie.blocked {
            let busy = view
                .blocked
                .iter()
                .any(|row| row.user.id == user_id && row.busy);
            return MatchState::Blocked { busy };
        }
        match tie.friendship {
            FriendshipState::Friends { .. } => return MatchState::Friends,
            FriendshipState::RequestReceived { friendship_id } => {
                return MatchState::RequestReceived { friendship_id };
            }
            FriendshipState::RequestSent { friendship_id } => {
                return MatchState::RequestSent {
                    friendship_id: Some(friendship_id),
                };
            }
            FriendshipState::None => {}
        }
    }
    if sent {
        return MatchState::RequestSent {
            friendship_id: None,
        };
    }
    if sending {
        MatchState::Sending
    } else {
        MatchState::None
    }
}

/// "5 people on moss.social", "1 person on moss.social".
pub(crate) fn people_on(count: usize, instance: &str) -> String {
    let who = if count == 1 { "person" } else { "people" };
    if instance.is_empty() {
        format!("{count} {who}")
    } else {
        format!("{count} {who} on {instance}")
    }
}

/// An instance's two-letter mark: "MS" for moss.social, "12" for 127.0.0.1:3999.
pub(crate) fn instance_initials(instance: &str) -> String {
    let parts: Vec<&str> = instance
        .split(['.', ':', '-'])
        .filter(|part| !part.is_empty())
        .collect();
    let mut initials: String = match parts.as_slice() {
        [] => String::new(),
        [one] => one.chars().take(2).collect(),
        // An address ("127.0.0.1"): its first two digits.
        [first, ..] if first.starts_with(|c: char| c.is_ascii_digit()) => {
            first.chars().take(2).collect()
        }
        [first, second, ..] => first
            .chars()
            .take(1)
            .chain(second.chars().take(1))
            .collect(),
    };
    initials.make_ascii_uppercase();
    initials
}

impl AddFriendForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = vec![cx.subscribe_in(&field, window, Self::on_field_event)];
        Self {
            field,
            model: PickerModel::new(false),
            debounce: None,
            view: FriendsView::default(),
            instance: SharedString::default(),
            sending: Default::default(),
            sent: Default::default(),
            error: None,
            clock: Default::default(),
            time: Default::default(),
            servers: None,
            server: None,
            _subscriptions: subscriptions,
        }
    }

    fn on_field_event(
        &mut self,
        field: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let InputEvent::Change = event {
            let text = field.read(cx).value().to_string();
            self.query_changed(&text, cx);
        }
    }

    /// The field's text changed: (re)start the debounce, or settle at once on an empty query.
    pub(crate) fn query_changed(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.model.set_text(text) {
            self.debounce = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(DEBOUNCE).await;
                this.update(cx, |this, cx| {
                    this.debounce = None;
                    if let Some(query) = this.model.debounce_elapsed() {
                        let event = FriendsEvent::Add(AddFriendEvent::Search { query });
                        cx.emit(event.on(this.server.clone()));
                    }
                    cx.notify();
                })
                .ok();
            }));
        } else if text.trim().is_empty() {
            self.debounce = None;
        }
        cx.notify();
    }

    pub(crate) fn set_view(&mut self, view: FriendsView, cx: &mut Context<Self>) {
        // A sent request the view now holds (or that became a friendship) needs no mark.
        self.sent.retain(|user_id| {
            !view.outgoing.iter().any(|row| &row.user.id == user_id)
                && !view.friends.iter().any(|row| &row.user.id == user_id)
        });
        self.view = view;
        cx.notify();
    }

    pub(crate) fn set_instance(&mut self, instance: SharedString, cx: &mut Context<Self>) {
        self.instance = instance;
        cx.notify();
    }

    pub(crate) fn set_excluded(&mut self, user_ids: Vec<String>, cx: &mut Context<Self>) {
        self.model.set_excluded(user_ids);
        cx.notify();
    }

    /// What `Core::search_users` returned for `query`, or its error's message.
    pub fn set_results(
        &mut self,
        query: &str,
        results: Result<Vec<UserView>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.model.accept(query, results) {
            cx.notify();
        }
    }

    /// Where the request to `user_id` got to.
    pub fn set_outcome(&mut self, user_id: &str, outcome: AddOutcome, cx: &mut Context<Self>) {
        match outcome {
            AddOutcome::Sending => {
                self.sending.insert(user_id.to_owned());
                self.error = None;
            }
            AddOutcome::Idle => {
                self.sending.remove(user_id);
            }
            AddOutcome::Sent => {
                self.sending.remove(user_id);
                // "Request sent" until the requests are read again, even if that read fails.
                if !self.view.outgoing.iter().any(|row| row.user.id == user_id) {
                    self.sent.insert(user_id.to_owned());
                }
            }
            AddOutcome::Failed(error) => {
                self.sending.remove(user_id);
                self.error = Some(friendly_error(&error));
            }
        }
        cx.notify();
    }

    pub fn is_sending(&self, user_id: &str) -> bool {
        self.sending.contains(user_id)
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn focus_field(&self, window: &mut Window, cx: &mut App) {
        self.field.update(cx, |field, cx| field.focus(window, cx));
    }

    /// Shows `query` in the field with `found` under it, as if searched: for stories and tests.
    #[cfg(any(test, feature = "stories"))]
    pub(crate) fn preset(
        &mut self,
        query: &str,
        found: Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.field.update(cx, |field, cx| {
            field.set_value(query.to_owned(), window, cx)
        });
        self.model.preset(query, found);
        self.debounce = None;
        cx.notify();
    }

    fn send(&mut self, user_id: String, cx: &mut Context<Self>) {
        if self.sending.contains(&user_id) || self.sent.contains(&user_id) {
            return;
        }
        cx.emit(FriendsEvent::Add(AddFriendEvent::Send { user_id }).on(self.server.clone()));
    }

    fn match_action(&self, user: &UserView, touch: bool, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let size = if touch {
            ControlSize::Md
        } else {
            ControlSize::Sm
        };
        let state = match_state(
            &self.view,
            &user.id,
            self.sending.contains(&user.id),
            self.sent.contains(&user.id),
        );
        let name = user_name(user);
        match state {
            MatchState::None | MatchState::Sending => {
                let user_id = user.id.clone();
                Button::new(
                    SharedString::from(format!("add-friend-send-{}", user.id)),
                    "Send request",
                )
                .accessibility_label(format!("Send {name} a friend request"))
                .primary()
                .size(size)
                .loading(state == MatchState::Sending)
                .on_click(cx.listener(move |form, _, _, cx| form.send(user_id.clone(), cx)))
                .into_any_element()
            }
            MatchState::RequestReceived { friendship_id } => Button::new(
                SharedString::from(format!("add-friend-accept-{}", user.id)),
                "Accept",
            )
            .accessibility_label(format!("Accept {name}'s friend request"))
            .soft()
            .size(size)
            .start_icon(LoungeIcon::Check)
            .on_click(cx.listener(move |form, _, _, cx| {
                let event = FriendsEvent::Accept {
                    friendship_id: friendship_id.clone(),
                };
                cx.emit(event.on(form.server.clone()))
            }))
            .into_any_element(),
            MatchState::RequestSent { .. } => div()
                .id(SharedString::from(format!("add-friend-sent-{}", user.id)))
                .test_support()
                .flex()
                .items_center()
                .gap(spacing(0.75))
                .px(spacing(1.5))
                .h(px(32.))
                .rounded(px(RADIUS_FULL))
                .bg(sem.role.positive.opacity(0.12))
                .text_color(sem.role.positive)
                .child(
                    Icon::new(LoungeIcon::Check)
                        .size(ICON_SM)
                        .color(sem.role.positive),
                )
                .child(text(Variant::Body2, "Request sent").font_weight(FontWeight(600.)))
                .into_any_element(),
            MatchState::Blocked { busy } => {
                let user_id = user.id.clone();
                Button::new(
                    SharedString::from(format!("add-friend-unblock-{}", user.id)),
                    "Unblock",
                )
                .accessibility_label(format!("Unblock {name}"))
                .soft()
                .size(size)
                .loading(busy)
                .on_click(cx.listener(move |form, _, _, cx| {
                    let event = FriendsEvent::Unblock {
                        user_id: user_id.clone(),
                    };
                    cx.emit(event.on(form.server.clone()))
                }))
                .into_any_element()
            }
            MatchState::Friends => div()
                .id(SharedString::from(format!(
                    "add-friend-friends-{}",
                    user.id
                )))
                .test_support()
                .flex()
                .items_center()
                .gap(spacing(0.75))
                .px(spacing(1.5))
                .text_color(sem.role.text_secondary)
                .child(
                    Icon::new(LoungeIcon::Users)
                        .size(ICON_SM)
                        .color(sem.role.text_secondary),
                )
                .child(text(Variant::Body2, "Friends"))
                .into_any_element(),
        }
    }

    fn results(&self, touch: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let sem = cx.sem().clone();
        let note = |content: String| {
            text(Variant::Body2, content)
                .px(spacing(1.))
                .py(spacing(1.))
                .text_color(sem.role.text_secondary)
                .into_any_element()
        };
        match self.model.found().clone() {
            Found::Idle => Vec::new(),
            Found::Loading => vec![
                div()
                    .id("add-friend-searching")
                    .test_support()
                    .role(Role::ProgressIndicator)
                    .aria_label("Searching")
                    .flex()
                    .items_center()
                    .gap(spacing(1.))
                    .px(spacing(1.))
                    .py(spacing(1.))
                    .child(Spinner::new("add-friend-spinner"))
                    .child(text(Variant::Body2, "Searching…").text_color(sem.role.text_secondary))
                    .into_any_element(),
            ],
            Found::Failed(_) => vec![note("Couldn't search. Try again in a moment.".into())],
            Found::Ready(_) => {
                let options = self.model.options();
                if options.is_empty() {
                    let place = if self.instance.is_empty() {
                        String::new()
                    } else {
                        format!(" on {}", self.instance)
                    };
                    return vec![note(format!("No one{place} matches that username."))];
                }
                let mut rows = vec![
                    super::panel::section_label(
                        "add-friend-count".into(),
                        people_on(options.len(), &self.instance),
                        None,
                        None,
                        cx,
                    )
                    .into_any_element(),
                ];
                for user in &options {
                    let secondary = match match_state(&self.view, &user.id, false, false) {
                        MatchState::RequestReceived { .. } => "Sent you a request".to_owned(),
                        MatchState::Blocked { .. } => "Blocked".to_owned(),
                        _ => format!("@{}", user.username),
                    };
                    let action = self.match_action(user, touch, cx);
                    rows.push(person_row(
                        SharedString::from(format!("add-friend-match-{}", user.id)),
                        user,
                        None,
                        secondary,
                        false,
                        touch,
                        vec![action],
                        None,
                        self.server.as_ref(),
                        cx,
                    ));
                }
                rows
            }
        }
    }

    fn waiting(&self, touch: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.view.outgoing.is_empty() {
            return Vec::new();
        }
        let sem = cx.sem().clone();
        let now = self.clock.now_ms();
        let mut rows = vec![
            div()
                .mt(spacing(1.))
                .child(super::panel::section_label(
                    "add-friend-waiting".into(),
                    "Waiting for an answer".into(),
                    Some(self.view.outgoing.len()),
                    None,
                    cx,
                ))
                .into_any_element(),
        ];
        for row in self.view.outgoing.clone() {
            let name = user_name(&row.user);
            let secondary = super::panel::where_and_when(
                &self.instance,
                &request_date(&self.time, now, row.sent_at_ms),
            );
            let id = row.friendship_id.clone();
            let cancel = IconButton::new(
                ElementId::Name(format!("add-friend-cancel-{id}").into()),
                LoungeIcon::X,
                format!("Cancel request to {name}"),
            )
            .variant(IconButtonVariant::Soft)
            .size(if touch {
                ControlSize::Lg
            } else {
                ControlSize::Md
            })
            .color(sem.role.text_secondary)
            .disabled(row.busy)
            .on_click(cx.listener(move |form, _, _, cx| {
                let event = FriendsEvent::Cancel {
                    friendship_id: id.clone(),
                };
                cx.emit(event.on(form.server.clone()))
            }))
            .into_any_element();
            rows.push(person_row(
                SharedString::from(format!("add-friend-waiting-{}", row.friendship_id)),
                &row.user,
                None,
                secondary,
                row.busy,
                touch,
                vec![cancel],
                None,
                self.server.as_ref(),
                cx,
            ));
        }
        rows
    }
}

impl Render for AddFriendForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let touch = is_phone(window);
        let sem = cx.sem().clone();
        let instance = self.instance.clone();
        // With several servers the choice of one stands where the instance is named.
        let choice = self.servers.as_ref().map(|servers| {
            div()
                .w_full()
                .px(spacing(1.))
                .pt(spacing(1.))
                .child(servers.field("add-friend-server"))
        });
        let chip = (choice.is_none() && !instance.is_empty()).then(|| {
            div()
                .id("add-friend-instance")
                .test_support()
                .role(Role::Group)
                .aria_label(format!("Instance: {instance}"))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(spacing(1.))
                .h(px(if touch { 48. } else { 40. }))
                .pl(spacing(0.75))
                .pr(spacing(1.75))
                .rounded(px(RADIUS_FULL))
                .bg(sem.role.text.opacity(0.06))
                .child(
                    div()
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(sem.role.positive.opacity(0.85))
                        .text_color(sem.role.on_accent)
                        .child(
                            text(Variant::Caption, instance_initials(&instance))
                                .font_weight(FontWeight(700.)),
                        ),
                )
                .child(
                    text(Variant::Body2, instance.clone())
                        .font_weight(FontWeight(600.))
                        .text_color(sem.role.text),
                )
        });
        let field = TextField::new("add-friend-field", &self.field, "Username")
            .label_hidden()
            .shape(FieldShape::Round)
            .start_icon(LoungeIcon::Search)
            .placeholder("Search by username");
        let alert = self
            .error
            .clone()
            .map(|message| Alert::new("add-friend-error", Severity::Danger, message));
        let results = self.results(touch, cx);
        let waiting = self.waiting(touch, cx);
        let nothing =
            results.is_empty() && waiting.is_empty() && self.model.found() == &Found::Idle;
        div()
            .id("add-friend-form")
            .test_support()
            .role(Role::Group)
            .aria_label("Add friend")
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(0.5))
            .child(
                div()
                    .px(spacing(1.))
                    .pt(spacing(1.))
                    .flex()
                    .flex_col()
                    .gap(spacing(0.25))
                    .child(
                        text(Variant::H6, "Add friend")
                            .font_weight(FontWeight(700.))
                            .text_color(sem.role.text),
                    )
                    .child(
                        text(
                            Variant::Body2,
                            "Search for people by username. They get a request and can accept or decline.",
                        )
                        .text_color(sem.role.text_secondary),
                    ),
            )
            .children(choice)
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(spacing(1.))
                    .px(spacing(1.))
                    .py(spacing(1.))
                    .children(chip)
                    .child(div().flex_1().min_w_0().child(field)),
            )
            .children(alert)
            .children(results)
            .children(waiting)
            .when(nothing, |form| {
                form.child(empty_state(
                    "add-friend-empty",
                    LoungeIcon::UserPlus,
                    "Find someone to add",
                    ADD_IDLE,
                    None,
                    cx,
                ))
            })
    }
}
