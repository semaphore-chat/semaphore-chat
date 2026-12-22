//! What the side panels share: the heading, the empty and error blocks, relative times and icon
//! buttons with the design system's icons. The thread pane uses these too.

use crate::kit::with_tip;
use crate::kit::{Button, Icon, IconButton, LiveElement, Variant, icon_path, spacing, text};
use crate::shell::PHONE;
use crate::theme::SemTheme;
use gpui_kit::accesskit::Live;
use gpui_kit::base;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::MessageRow;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{SPACE_SM, TEXT_TITLE};
use std::ops::Range;

/// `TOUCH_TARGETS.MINIMUM`.
pub(crate) const TOUCH_TARGET: f32 = 44.;

/// The panel fills a phone's screen there, so it takes the touch layout.
pub(crate) fn is_phone(window: &Window) -> bool {
    f32::from(window.viewport_size().width) < PHONE
}

/// One of the web's icons at a fixed size.
pub(crate) fn design_icon(icon: LoungeIcon, size: f32, color: Hsla) -> Svg {
    svg()
        .path(icon_path(icon))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// MuiIconButton `size="small"` with a web icon, or a 44px target on touch.
pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    icon: LoungeIcon,
    label: impl Into<SharedString>,
    touch: bool,
    color: Hsla,
    cx: &App,
) -> base::Button {
    let label: SharedString = label.into();
    with_tip(
        untipped_icon_button(id, icon, label.clone(), touch, color, cx),
        label,
    )
}

/// [`icon_button`] without its tooltip, for one that opens a menu: the caller adds it while the
/// menu is closed.
pub(crate) fn untipped_icon_button(
    id: impl Into<ElementId>,
    icon: LoungeIcon,
    label: impl Into<SharedString>,
    touch: bool,
    color: Hsla,
    cx: &App,
) -> base::Button {
    let sem = cx.sem();
    let (hover, focus) = (
        sem.role
            .text
            .opacity(semaphore_design::lounge::STATE_PRESSED),
        sem.role
            .text
            .opacity(semaphore_design::lounge::STATE_PRESSED),
    );
    let side = if touch { TOUCH_TARGET } else { 34. };
    base::Button::new(id)
        .accessibility_label(label)
        .size(px(side))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .focus_visible(move |style| style.bg(focus))
        .child(design_icon(icon, 20., color))
}

/// A panel's header, as the web's PanelPane headers and the thread's: the heading (`title`, an
/// h2 under the screen's own) and Close at the end.
pub(crate) fn panel_heading(
    id: &'static str,
    title: impl Into<SharedString>,
    close_id: &'static str,
    close_label: &'static str,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let title: SharedString = title.into();
    div()
        .flex()
        .items_center()
        .gap(px(SPACE_SM))
        .min_w_0()
        .child(
            crate::kit::type_text(TEXT_TITLE, title.clone())
                .id(id)
                .test_support()
                .role(Role::Heading)
                .aria_label(title)
                .flex_1()
                .min_w_0()
                .truncate(),
        )
        .child(IconButton::new(close_id, LoungeIcon::X, close_label).on_click(on_close))
}

/// The old panels' header: a primary-coloured icon, the title, then `actions` at the end. Only
/// the notification centre still draws it (B14).
pub(crate) fn panel_header(
    icon: LoungeIcon,
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    actions: Vec<AnyElement>,
    touch: bool,
    cx: &App,
) -> Div {
    let sem = cx.sem();
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .gap(spacing(1.))
        .px(spacing(2.))
        .py(spacing(if touch { 0.5 } else { 1.5 }))
        .min_h(px(if touch { 56. } else { 64. }))
        .border_b_1()
        .border_color(sem.role.hairline)
        .bg(sem.role.surface)
        .child(
            div()
                .flex()
                .items_center()
                .gap(spacing(1.))
                .min_w_0()
                .flex_1()
                .child(design_icon(icon, 24., sem.role.accent))
                .child(
                    text(Variant::H6, title)
                        .text_color(sem.role.text)
                        .flex_shrink_0(),
                )
                .children(subtitle.map(|subtitle| {
                    text(Variant::Caption, subtitle)
                        .text_color(sem.role.text_secondary)
                        .min_w_0()
                        .truncate()
                })),
        )
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(4.))
                .children(actions),
        )
}

/// A centred icon, line and hint: the empty states of the pins and thread panels.
pub(crate) fn empty_block(
    icon: LoungeIcon,
    title: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    cx: &App,
) -> Div {
    let sem = cx.sem();
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .py(spacing(4.))
        .px(spacing(2.))
        .gap(px(4.))
        .child(design_icon(icon, 48., sem.role.text_dim).mb(spacing(1.)))
        .child(
            text(Variant::Body2, title)
                .text_color(sem.role.text_secondary)
                .text_center(),
        )
        .child(
            text(Variant::Caption, hint)
                .text_color(sem.role.text_secondary)
                .text_center(),
        )
}

/// `ListState`'s compact error: a tinted icon, a title, a line, and "Try again".
pub(crate) fn error_block(
    id: &'static str,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    on_retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let sem = cx.sem();
    let tint = sem
        .role
        .danger
        .opacity(if sem.is_dark { 0.16 } else { 0.1 });
    let title: SharedString = title.into();
    let description: SharedString = description.into();
    // `ListState`'s error on the web is `role="alert"`: assertive. AccessKit has no name from
    // child text, so the label is the sentence a screen reader reads.
    let label = SharedString::from(format!("{title}. {description}"));
    div()
        .id(SharedString::from(format!("{id}-block")))
        .test_support()
        .role(Role::Alert)
        .aria_label(label)
        .aria_live(Live::Assertive)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .px(px(16.))
        .py(px(24.))
        .child(
            div()
                .size(px(56.))
                .mb(px(12.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(tint)
                .child(design_icon(LoungeIcon::CircleAlert, 32., sem.role.danger)),
        )
        .child(
            text(Variant::Subtitle2, title.clone())
                .font_weight(FontWeight(600.))
                .text_color(sem.role.text)
                .mb(px(4.))
                .text_center(),
        )
        .child(
            text(Variant::Caption, description.clone())
                .text_color(sem.role.text_secondary)
                .max_w(px(300.))
                .mb(px(12.))
                .text_center(),
        )
        .child(Button::new(id, "Try again").soft().on_click(on_retry))
        .into_any_element()
}

/// The same error block with one of the design system's icons, for the screens that are on the
/// kit: the title, the line and Try again, exactly as [`error_block`] lays them out.
pub(crate) fn error_block_lounge(
    id: &'static str,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    on_retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let sem = cx.sem();
    let tint = sem
        .role
        .danger
        .opacity(if sem.is_dark { 0.16 } else { 0.1 });
    let title: SharedString = title.into();
    let description: SharedString = description.into();
    let label = SharedString::from(format!("{title}. {description}"));
    div()
        .id(SharedString::from(format!("{id}-block")))
        .test_support()
        .role(Role::Alert)
        .aria_label(label)
        .aria_live(Live::Assertive)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .px(spacing(2.))
        .py(spacing(3.))
        .child(
            div()
                .size(px(56.))
                .mb(spacing(1.5))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(tint)
                .child(
                    Icon::new(LoungeIcon::CircleAlert)
                        .size(32.)
                        .color(sem.role.danger),
                ),
        )
        .child(
            text(Variant::Subtitle2, title.clone())
                .font_weight(FontWeight(600.))
                .text_color(sem.role.text)
                .mb(spacing(0.5))
                .text_center(),
        )
        .child(
            text(Variant::Caption, description.clone())
                .text_color(sem.role.text_secondary)
                .max_w(px(300.))
                .mb(spacing(1.5))
                .text_center(),
        )
        .child(Button::new(id, "Try again").soft().on_click(on_retry))
        .into_any_element()
}

/// date-fns' `formatDistanceToNow(.., { addSuffix: true })`, in English, as the web shows it.
pub(crate) fn relative_time(now_ms: i64, then_ms: i64) -> String {
    let seconds = (now_ms - then_ms) as f64 / 1000.;
    let future = seconds < 0.;
    let seconds = seconds.abs();
    let minutes = (seconds / 60.).round() as i64;
    let distance = if seconds < 30. {
        "less than a minute".to_owned()
    } else if minutes < 2 {
        "1 minute".to_owned()
    } else if minutes < 45 {
        format!("{minutes} minutes")
    } else if minutes < 90 {
        "about 1 hour".to_owned()
    } else if minutes < 1440 {
        format!("about {} hours", (minutes as f64 / 60.).round() as i64)
    } else if minutes < 2520 {
        "1 day".to_owned()
    } else if minutes < 43200 {
        format!("{} days", (minutes as f64 / 1440.).round() as i64)
    } else if minutes < 86400 {
        let months = (minutes as f64 / 43200.).round() as i64;
        format!("about {months} month{}", if months == 1 { "" } else { "s" })
    } else if minutes < 525_600 {
        format!(
            "{} months",
            (minutes as f64 / 43200.).round().max(2.) as i64
        )
    } else {
        // A year and up: "about", "over" or "almost", by the months left over.
        let months = minutes / 43200;
        let years = months / 12;
        let rest = months % 12;
        if rest < 3 {
            format!("about {years} year{}", if years == 1 { "" } else { "s" })
        } else if rest < 9 {
            format!("over {years} year{}", if years == 1 { "" } else { "s" })
        } else {
            format!("almost {} years", years + 1)
        }
    };
    if future {
        format!("in {distance}")
    } else {
        format!("{distance} ago")
    }
}

/// A message's words as a panel previews them: as the row draws them (an emoji as its `:name:`,
/// a link as its drawn label), on one line and without bidi controls. Cut short, a preview never
/// ends inside a link: the cut goes before it, so no link reads as a shorter address.
pub(crate) fn message_preview(row: &MessageRow, max_chars: Option<usize>) -> String {
    let (display, links) = crate::messages::plain_text_with_links(row);
    preview_cut(&display, &links, max_chars)
}

/// The message text a panel previews: the display string on one line, as the web joins spans,
/// without bidi controls, so nothing in a message can reorder how its preview reads.
pub(crate) fn preview_text(display: &str, max_chars: Option<usize>) -> String {
    preview_cut(display, &[], max_chars)
}

/// [`preview_text`] for a display string whose `links` (byte ranges) are kept whole or left out.
fn preview_cut(display: &str, links: &[Range<usize>], max_chars: Option<usize>) -> String {
    // Each character kept, with the link it belongs to: whitespace runs fold into one space and
    // bidi controls go, as `strip_bidi` and the web's join do.
    let mut kept: Vec<(char, Option<usize>)> = Vec::new();
    let mut gap = false;
    for (at, c) in display.char_indices() {
        if semaphore_design::chat::is_bidi_control(c) {
            continue;
        }
        if c.is_whitespace() {
            gap = !kept.is_empty();
            continue;
        }
        if gap {
            kept.push((' ', None));
            gap = false;
        }
        let link = links.iter().position(|link| link.contains(&at));
        kept.push((c, link));
    }
    match max_chars {
        Some(max) if kept.len() > max => {
            let mut cut = max;
            // The cut falls inside a link: it goes before the link instead.
            if let Some(link) = kept[cut].1
                && cut > 0
                && kept[cut - 1].1 == Some(link)
            {
                while cut > 0 && kept[cut - 1].1 == Some(link) {
                    cut -= 1;
                }
            }
            let words: String = kept[..cut].iter().map(|(c, _)| *c).collect();
            format!("{}...", words.trim_end())
        }
        _ => kept.into_iter().map(|(c, _)| c).collect(),
    }
}

/// The app's display clock: what every "5m ago", "Today" and "Yesterday" is measured from. The real
/// one, or a fixed instant when a rig or a story pins it (the rigs pin it so screenshots compare).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PanelClock {
    fixed_now_ms: Option<i64>,
}

impl PanelClock {
    pub fn fixed(now_ms: i64) -> Self {
        Self {
            fixed_now_ms: Some(now_ms),
        }
    }

    pub fn now_ms(&self) -> i64 {
        self.fixed_now_ms
            .unwrap_or_else(|| jiff::Timestamp::now().as_millisecond())
    }

    /// Whether this is the real clock. Anything that must keep moving with real time (a timeout
    /// counting down, a "left" label refreshing every second) is off when a rig pins it.
    pub fn is_real(&self) -> bool {
        self.fixed_now_ms.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    const MIN: i64 = 60_000;

    #[test]
    fn relative_times_read_like_date_fns() {
        let now = 1_000_000_000_000;
        assert_eq!(relative_time(now, now - 10_000), "less than a minute ago");
        assert_eq!(relative_time(now, now - MIN), "1 minute ago");
        assert_eq!(relative_time(now, now - 5 * MIN), "5 minutes ago");
        assert_eq!(relative_time(now, now - 60 * MIN), "about 1 hour ago");
        assert_eq!(relative_time(now, now - 5 * 60 * MIN), "about 5 hours ago");
        assert_eq!(relative_time(now, now - 30 * 60 * MIN), "1 day ago");
        assert_eq!(relative_time(now, now - 3 * 1440 * MIN), "3 days ago");
        assert_eq!(
            relative_time(now, now - 40 * 1440 * MIN),
            "about 1 month ago"
        );
        assert_eq!(relative_time(now, now - 100 * 1440 * MIN), "3 months ago");
        assert_eq!(
            relative_time(now, now - 400 * 1440 * MIN),
            "about 1 year ago"
        );
        assert_eq!(
            relative_time(now, now - 700 * 1440 * MIN),
            "almost 2 years ago"
        );
        assert_eq!(relative_time(now, now + 5 * MIN), "in 5 minutes");
    }

    #[test]
    fn a_fixed_clock_drives_relative_times_exactly() {
        let clock = PanelClock::fixed(1_793_895_120_000);
        let now = clock.now_ms();
        assert!(!clock.is_real(), "a pinned clock is not the real one");
        // A minute: one millisecond either side of the label.
        assert_eq!(relative_time(now, now - 29_999), "less than a minute ago");
        assert_eq!(relative_time(now, now - 30_000), "1 minute ago");
        // An hour: 44 minutes, then 45 round to "about 1 hour".
        assert_eq!(relative_time(now, now - 44 * MIN), "44 minutes ago");
        assert_eq!(relative_time(now, now - 45 * MIN), "about 1 hour ago");
        // A day: the last minute of "about 24 hours", then "1 day".
        assert_eq!(relative_time(now, now - 1439 * MIN), "about 24 hours ago");
        assert_eq!(relative_time(now, now - 1440 * MIN), "1 day ago");
    }

    #[test]
    fn the_default_clock_is_the_real_one() {
        let clock = PanelClock::default();
        assert!(clock.is_real(), "unpinned means the real clock");
        let real = jiff::Timestamp::now().as_millisecond();
        assert!(
            (clock.now_ms() - real).abs() < 5_000,
            "{} is not now ({real})",
            clock.now_ms()
        );
    }

    #[test]
    fn previews_join_lines_and_cut_like_the_web() {
        assert_eq!(preview_text("a\n\nb  c", None), "a b c");
        assert_eq!(preview_text("abcdef", Some(3)), "abc...");
        assert_eq!(preview_text("abc", Some(3)), "abc");
    }

    #[test]
    fn a_cut_never_falls_inside_a_link() {
        use crate::messages::fixture::{self, Body, NOW_MS};
        let row = fixture::message(
            1,
            fixture::user("u-ava", "ava", Some("Ava Chen")),
            NOW_MS,
            Body::default()
                .text("see ")
                .link(
                    "https://example.com/a/long/path",
                    "https://example.com/a/long/path",
                )
                .text(" for more"),
        );
        // "see https://exa" would end inside the link: the cut goes before it.
        assert_eq!(message_preview(&row, Some(15)), "see...");
        // A cut after the link keeps it whole.
        assert_eq!(
            message_preview(&row, Some(38)),
            "see https://example.com/a/long/path fo..."
        );
        // Right at its end, or long enough for everything: whole.
        assert_eq!(
            message_preview(&row, Some(35)),
            "see https://example.com/a/long/path..."
        );
        assert_eq!(
            message_preview(&row, None),
            "see https://example.com/a/long/path for more"
        );
        // A message that is all link, cut: nothing of the link.
        let only = fixture::message(
            2,
            fixture::user("u-ava", "ava", Some("Ava Chen")),
            NOW_MS,
            Body::default().link("https://example.com/x", "https://example.com/x"),
        );
        assert_eq!(message_preview(&only, Some(10)), "...");
    }
}

#[cfg(test)]
mod preview_tests {
    use super::preview_text;
    use std::prelude::rust_2024::test;

    #[test]
    fn a_preview_drops_bidi_controls() {
        assert_eq!(
            preview_text("pay at \u{202E}https://evil.example/moc.knab//:sptth", None),
            "pay at https://evil.example/moc.knab//:sptth"
        );
        assert_eq!(preview_text("a\u{2066}b\u{2069} c", None), "ab c");
    }
}
