//! What the moderation views are drawn with: groups, rows, chips, and the reason field and its
//! counter.

use super::format::{Tone, reason_counter, reason_error};
use crate::dms::face::user_face;
use crate::dms::names::user_name;
use crate::kit::{Skeleton, TextField, Variant, spacing, text};
use crate::panel::common::design_icon;
use crate::theme::{Sem, SemTheme};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::TextareaState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::UserView;
use semaphore_design::Icon as DesignIcon;
use semaphore_design::lounge::RADIUS_SM;

pub(super) type Observed = gpui_kit::base::ObservedElement<Stateful<Div>>;

pub(super) fn tone_color(tone: Tone, sem: &Sem) -> Hsla {
    match tone {
        Tone::Error => sem.role.danger,
        Tone::Success => sem.role.positive,
        Tone::Warning => sem.role.warning,
        Tone::Primary => sem.role.accent,
        Tone::Neutral => sem.role.text_secondary,
    }
}

/// A status pill in the tone the web's `Chip color=…` stands for.
pub(super) fn tone_chip(
    label: impl Into<SharedString>,
    tone: crate::kit::PillTone,
) -> crate::kit::Pill {
    crate::kit::Pill::new(label).tone(tone)
}

/// The pill tone for one of the log's tones.
pub(super) fn tone_pill(tone: Tone) -> crate::kit::PillTone {
    use crate::kit::PillTone;
    match tone {
        Tone::Error => PillTone::Danger,
        Tone::Success => PillTone::Positive,
        Tone::Warning => PillTone::Warning,
        Tone::Primary => PillTone::Accent,
        Tone::Neutral => PillTone::Neutral,
    }
}

/// A titled group: its heading (and what sits at its right) over its body, with a heading's
/// spacing rather than a box.
pub(super) fn card(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    trailing: Option<AnyElement>,
    body: impl IntoElement,
    cx: &App,
) -> Observed {
    let sem = cx.sem();
    let title = title.into();
    div()
        .id(id)
        .test_support()
        .role(Role::Region)
        .aria_label(title.clone())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(spacing(1.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(spacing(1.))
                .child(
                    text(Variant::Subtitle2, title)
                        .min_w_0()
                        .text_color(sem.role.text),
                )
                .children(trailing),
        )
        .child(div().flex().flex_col().gap(spacing(1.)).child(body))
}

/// A list's container, for its accessible name.
pub(super) fn list(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Observed {
    div()
        .id(id)
        .test_support()
        .role(Role::List)
        .aria_label(label.into())
        .w_full()
        .flex()
        .flex_col()
        .gap(spacing(1.))
}

/// A list row with the web's divider border.
pub(super) fn row(id: impl Into<ElementId>, label: impl Into<SharedString>, cx: &App) -> Observed {
    let sem = cx.sem();
    div()
        .id(id)
        .test_support()
        .role(Role::ListItem)
        .aria_label(label.into())
        .w_full()
        .min_w_0()
        .flex()
        .items_start()
        .gap(spacing(1.5))
        .px(spacing(1.5))
        .py(spacing(1.))
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(sem.role.hairline)
}

/// A muted line where a list would be.
pub(super) fn empty_line(content: impl Into<SharedString>, cx: &App) -> Div {
    div().py(spacing(2.)).flex().justify_center().child(
        text(Variant::Body2, content)
            .text_color(cx.sem().role.text_secondary)
            .text_center(),
    )
}

/// Skeleton rows while a list loads.
pub(super) fn loading_rows(id: &'static str, label: &'static str, rows: usize) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .role(Role::ProgressIndicator)
        .aria_label(label)
        .flex()
        .flex_col()
        .gap(spacing(1.))
        .children((0..rows).map(|index| {
            div()
                .flex()
                .items_center()
                .gap(spacing(2.))
                .px(spacing(1.5))
                .py(spacing(1.))
                .child(Skeleton::circle(
                    (id, index * 3),
                    crate::kit::AvatarSize::Md,
                ))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            Skeleton::text((id, index * 3 + 1), 1)
                                .width(relative(0.5))
                                .line(crate::kit::SkeletonLine::Body),
                        )
                        .child(
                            Skeleton::text((id, index * 3 + 2), 1)
                                .width(relative(0.3))
                                .line(crate::kit::SkeletonLine::Small),
                        ),
                )
        }))
        .into_any_element()
}

/// A face and the name the web shows, cut to fit.
pub(super) fn face_and_name(user: &UserView, size: crate::kit::AvatarSize, cx: &App) -> Div {
    let sem = cx.sem();
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap(spacing(1.))
        .child(user_face(user, size, None, cx))
        .child(
            text(Variant::Subtitle2, user_name(user))
                .min_w_0()
                .truncate()
                .text_color(sem.role.text),
        )
}

/// Why something is off: a lock and the reason, where a tooltip wouldn't reach a phone.
pub(super) fn locked_note(
    id: impl Into<ElementId>,
    reason: impl Into<SharedString>,
    cx: &App,
) -> Observed {
    let sem = cx.sem();
    let reason = reason.into();
    div()
        .id(id)
        .test_support()
        .role(Role::Note)
        .aria_label(reason.clone())
        .flex()
        .items_center()
        .gap(spacing(1.))
        .child(design_icon(
            DesignIcon::LockOutlined,
            16.,
            sem.role.text_secondary,
        ))
        .child(
            text(Variant::Caption, reason)
                .flex_1()
                .min_w_0()
                .text_color(sem.role.text_secondary),
        )
}

/// The reason field: the kit's multiline field with "Reason (optional)" and a counter that says
/// why past the cap.
pub(super) fn reason_field(
    id: &'static str,
    state: &Entity<TextareaState>,
    disabled: bool,
    _window: &Window,
    cx: &App,
) -> Div {
    let value = state.read(cx).value().to_string();
    let error = reason_error(&value);
    let counter = reason_counter(&value);
    let helper = match &error {
        Some(error) => format!("{error} \u{b7} {counter}"),
        None => counter,
    };
    div().w_full().child(
        TextField::multiline(id, state, "Reason (optional)")
            .placeholder("Shown in the moderation log")
            .helper(helper)
            .error(error.is_some())
            .disabled(disabled),
    )
}
