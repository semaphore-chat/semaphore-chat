//! Labels, the level tooltip and the settings form's patch, then the centre, the menu and the
//! settings section in a window: every event they emit, mark-read ones above all.

use super::*;
use crate::dms::rig::rig;
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestQueryExt as _;
use semaphore_core::model::{
    Conversation, ErrorView, LoadState, NotificationKind, NotificationRow, NotificationSettings,
    NotificationSettingsView, UserView,
};

fn author() -> UserView {
    UserView {
        id: "u-ava".into(),
        username: "ava".into(),
        display_name: Some("Ava".into()),
        avatar_file_id: None,
    }
}

fn link() -> MessageLink {
    MessageLink {
        community_id: Some("c".into()),
        conversation: Conversation::Channel { id: "ch".into() },
        message_id: Some("m".into()),
    }
}

fn row(id: &str, kind: NotificationKind, read: bool) -> NotificationRow {
    NotificationRow {
        id: id.into(),
        kind,
        author: author(),
        link: link(),
        parent_message_id: (kind == NotificationKind::ThreadReply).then(|| "p".to_owned()),
        channel_name: Some("general".into()),
        preview: "hello".into(),
        created_at_ms: 0,
        read,
    }
}

fn list(rows: Vec<NotificationRow>, has_more: bool) -> NotificationList {
    NotificationList {
        state: LoadState::Ready,
        unread_count: rows.iter().filter(|r| !r.read).count() as u32,
        rows,
        has_more,
    }
}

fn failed() -> LoadState {
    LoadState::Failed {
        error: ErrorView {
            code: "NETWORK".into(),
            message: "down".into(),
            retryable: true,
            retry_after_ms: None,
        },
    }
}

// ---- Words. ----

#[test]
fn kinds_are_labelled_as_the_web_labels_them() {
    assert_eq!(kind_label(NotificationKind::Mention), "Mentioned you");
    assert_eq!(
        kind_label(NotificationKind::DirectMessage),
        "Sent a message"
    );
    assert_eq!(kind_label(NotificationKind::ChannelMessage), "New message");
    assert_eq!(
        kind_label(NotificationKind::ThreadReply),
        "Replied in a thread"
    );
    let label = notification_label(&row("n", NotificationKind::Mention, false), 60_000);
    assert_eq!(
        label,
        "Ava mentioned you: hello, in #general, 1 minute ago, unread"
    );
    let mut empty = row("n", NotificationKind::DirectMessage, true);
    empty.preview.clear();
    empty.channel_name = None;
    assert_eq!(
        notification_label(&empty, 0),
        "Ava: New message, less than a minute ago"
    );
}

#[test]
fn a_fixed_display_clock_decides_the_age_label() {
    let clock = PanelClock::fixed(1_793_895_120_000);
    let now = clock.now_ms();
    let mut near = row("n", NotificationKind::DirectMessage, true);
    near.channel_name = None;
    near.preview.clear();
    // A minute: one millisecond either side of the label (seconds under 30 read as less than one).
    near.created_at_ms = now - 29_999;
    assert_eq!(
        notification_label(&near, clock.now_ms()),
        "Ava: New message, less than a minute ago"
    );
    near.created_at_ms = now - 30_000;
    assert_eq!(
        notification_label(&near, clock.now_ms()),
        "Ava: New message, 1 minute ago"
    );
    // An hour and a day.
    near.created_at_ms = now - 45 * 60_000;
    assert_eq!(
        notification_label(&near, clock.now_ms()),
        "Ava: New message, about 1 hour ago"
    );
    near.created_at_ms = now - 1440 * 60_000;
    assert_eq!(
        notification_label(&near, clock.now_ms()),
        "Ava: New message, 1 day ago"
    );
}

#[test]
fn the_tooltip_says_whether_the_level_is_the_default() {
    assert_eq!(
        level_tooltip(None, NotifyLevel::Mentions),
        "Notification settings: Only @mentions (default)"
    );
    assert_eq!(
        level_tooltip(Some(NotifyLevel::Muted), NotifyLevel::Mentions),
        "Notification settings: Nothing"
    );
}

// ---- The settings form. ----

#[test]
fn times_are_24_hour_hh_mm() {
    for good in ["00:00", "07:30", "23:59"] {
        assert!(valid_time(good), "{good}");
    }
    for bad in ["24:00", "7:30", "07:60", "0730", "ab:cd", ""] {
        assert!(!valid_time(bad), "{bad}");
    }
}

#[test]
fn the_patch_carries_only_what_changed() {
    let mut form = SettingsForm::new(NotificationSettings::default());
    assert!(!form.is_dirty());
    assert_eq!(form.patch(None), Ok(NotificationSettingsPatch::default()));
    form.draft.play_sound = false;
    form.draft.default_level = NotifyLevel::All;
    assert!(form.is_dirty());
    assert_eq!(
        form.patch(None),
        Ok(NotificationSettingsPatch {
            play_sound: Some(false),
            default_level: Some(NotifyLevel::All),
            ..NotificationSettingsPatch::default()
        })
    );
}

#[test]
fn new_hours_carry_the_local_zone_and_cleared_ones_are_empty() {
    let mut form = SettingsForm::new(NotificationSettings::default());
    form.draft.dnd = true;
    form.set_time(true, "22:00");
    assert_eq!(form.patch(None), Err(SettingsError::OneTime));
    form.set_time(false, " 07:00 ");
    let patch = form.patch(Some("Europe/Berlin")).unwrap();
    assert_eq!(patch.dnd, Some(true));
    assert_eq!(patch.dnd_start.as_deref(), Some("22:00"));
    assert_eq!(patch.dnd_end.as_deref(), Some("07:00"));
    assert_eq!(patch.dnd_timezone.as_deref(), Some("Europe/Berlin"));

    let mut saved = form.draft.clone();
    saved.dnd_timezone = Some("Europe/Berlin".into());
    let mut form = SettingsForm::new(saved);
    form.set_time(true, "");
    form.set_time(false, "");
    let patch = form.patch(Some("Europe/Berlin")).unwrap();
    assert_eq!(
        patch.dnd_start.as_deref(),
        Some(""),
        "cleared is sent as empty"
    );
    assert_eq!(patch.dnd_end.as_deref(), Some(""));
    assert_eq!(patch.dnd_timezone, None, "no hours, no zone");
    form.set_time(true, "9:00");
    assert_eq!(form.patch(None), Err(SettingsError::BadTime));
}

#[test]
fn only_until_changed_sends_both_hours() {
    let mut form = SettingsForm::new(NotificationSettings {
        dnd: true,
        dnd_start: Some("22:00".into()),
        dnd_end: Some("07:00".into()),
        ..NotificationSettings::default()
    });
    form.set_time(false, "09:00");
    let patch = form.patch(None).unwrap();
    assert_eq!(patch.dnd_start.as_deref(), Some("22:00"));
    assert_eq!(patch.dnd_end.as_deref(), Some("09:00"));
}

#[test]
fn turning_dnd_on_sends_the_hours_it_shows() {
    let mut form = SettingsForm::new(NotificationSettings {
        dnd_start: Some("23:00".into()),
        dnd_end: Some("06:00".into()),
        ..NotificationSettings::default()
    });
    form.set_dnd(true);
    let patch = form.patch(None).unwrap();
    assert_eq!(patch.dnd_start.as_deref(), Some("23:00"));
    assert_eq!(patch.dnd_end.as_deref(), Some("06:00"));
}

#[test]
fn hours_saved_without_a_zone_get_one_on_the_next_save() {
    let saved = NotificationSettings {
        dnd: true,
        dnd_start: Some("22:00".into()),
        dnd_end: Some("07:00".into()),
        ..NotificationSettings::default()
    };
    let mut form = SettingsForm::new(saved.clone());
    form.draft.play_sound = !saved.play_sound;
    let patch = form.patch(Some("Europe/Berlin")).unwrap();
    assert_eq!(patch.dnd_timezone.as_deref(), Some("Europe/Berlin"));
    assert_eq!(patch.dnd_start, None, "the hours themselves are unchanged");

    let mut elsewhere = saved;
    elsewhere.dnd_timezone = Some("America/New_York".into());
    let mut form = SettingsForm::new(elsewhere);
    form.draft.play_sound = !form.draft.play_sound;
    let patch = form.patch(Some("Europe/Berlin")).unwrap();
    assert_eq!(
        patch.dnd_timezone, None,
        "a stored zone moves only with the hours"
    );
}

#[test]
fn a_reload_keeps_unsaved_changes() {
    let mut form = SettingsForm::new(NotificationSettings::default());
    form.load(NotificationSettings {
        play_sound: false,
        ..NotificationSettings::default()
    });
    assert!(
        !form.draft.play_sound,
        "an untouched form follows the server"
    );
    form.draft.dm_notifications = false;
    form.load(NotificationSettings::default());
    assert!(
        !form.draft.dm_notifications,
        "a touched one keeps its changes"
    );
    assert!(form.is_dirty());
    form.discard();
    assert!(!form.is_dirty());
}

#[test]
fn turning_dnd_on_fills_the_default_hours_and_patches_them() {
    let mut form = SettingsForm::new(NotificationSettings::default());
    form.set_dnd(true);
    assert_eq!(form.draft.dnd_start.as_deref(), Some(DEFAULT_DND_START));
    assert_eq!(form.draft.dnd_end.as_deref(), Some(DEFAULT_DND_END));
    let patch = form.patch(Some("Europe/Berlin")).unwrap();
    assert_eq!(patch.dnd, Some(true));
    assert_eq!(patch.dnd_start.as_deref(), Some("22:00"));
    assert_eq!(patch.dnd_end.as_deref(), Some("08:00"));
    assert_eq!(patch.dnd_timezone.as_deref(), Some("Europe/Berlin"));
}

#[test]
fn turning_dnd_on_and_off_again_is_not_a_change() {
    let mut form = SettingsForm::new(NotificationSettings::default());
    form.set_dnd(true);
    form.set_dnd(false);
    assert!(!form.is_dirty());
    assert!(form.draft.dnd_start.is_none());
    assert!(form.draft.dnd_end.is_none());
    assert_eq!(form.patch(None), Ok(NotificationSettingsPatch::default()));
}

#[test]
fn a_saved_all_day_dnd_never_fills_hours() {
    let saved = NotificationSettings {
        dnd: true,
        dnd_start: None,
        dnd_end: None,
        ..NotificationSettings::default()
    };
    let mut form = SettingsForm::new(saved);
    form.set_dnd(false);
    assert!(form.draft.dnd_start.is_none());
    assert!(form.draft.dnd_end.is_none());
    form.set_dnd(true);
    assert!(form.draft.dnd_start.is_none());
    assert!(form.draft.dnd_end.is_none());
    assert!(!form.is_dirty());
}

#[test]
fn existing_dnd_hours_are_kept_when_toggled() {
    let saved = NotificationSettings {
        dnd: false,
        dnd_start: Some("23:00".into()),
        dnd_end: Some("06:00".into()),
        ..NotificationSettings::default()
    };
    let mut form = SettingsForm::new(saved);
    form.set_dnd(true);
    assert_eq!(form.draft.dnd_start.as_deref(), Some("23:00"));
    assert_eq!(form.draft.dnd_end.as_deref(), Some("06:00"));
    form.set_dnd(false);
    assert_eq!(form.draft.dnd_start.as_deref(), Some("23:00"));
    assert_eq!(form.draft.dnd_end.as_deref(), Some("06:00"));
}

// ---- The centre. ----

fn center(
    cx: &mut TestAppContext,
    list: NotificationList,
) -> crate::dms::rig::Rig<NotificationCenter, NotificationEvent> {
    rig(cx, 400., move |_, cx| {
        let mut center = NotificationCenter::new(cx);
        center.set_list(list, false, cx);
        center
    })
}

#[gpui_kit::test]
fn opening_an_unread_row_marks_it_read_first(cx: &mut TestAppContext) {
    let rig = center(
        cx,
        list(
            vec![
                row("a", NotificationKind::ThreadReply, false),
                row("b", NotificationKind::Mention, true),
            ],
            false,
        ),
    );
    rig.click(cx, "notification-a");
    rig.click(cx, "notification-b");
    assert_eq!(
        rig.events(),
        [
            NotificationEvent::MarkRead { id: "a".into() },
            NotificationEvent::Open {
                notification_id: "a".into(),
                link: link(),
                parent_message_id: Some("p".into()),
            },
            NotificationEvent::Open {
                notification_id: "b".into(),
                link: link(),
                parent_message_id: None,
            },
        ],
        "a read row only opens"
    );
}

#[gpui_kit::test]
fn mark_read_and_dismiss_act_on_their_row_alone(cx: &mut TestAppContext) {
    let rig = center(
        cx,
        list(
            vec![
                row("a", NotificationKind::Mention, false),
                row("b", NotificationKind::Mention, true),
            ],
            false,
        ),
    );
    assert!(
        !rig.has(cx, "notification-read-b"),
        "no mark read on a read row"
    );
    rig.click(cx, "notification-read-a");
    rig.click(cx, "notification-dismiss-b");
    rig.click(cx, "notifications-mark-all");
    rig.click(cx, "notifications-close");
    assert_eq!(
        rig.events(),
        [
            NotificationEvent::MarkRead { id: "a".into() },
            NotificationEvent::Dismiss { id: "b".into() },
            NotificationEvent::MarkAllRead,
            NotificationEvent::Close,
        ]
    );
}

#[gpui_kit::test]
fn mark_all_only_shows_with_something_unread(cx: &mut TestAppContext) {
    let rig = center(
        cx,
        list(vec![row("a", NotificationKind::Mention, true)], false),
    );
    assert!(!rig.has(cx, "notifications-mark-all"));
    assert!(!rig.has(cx, "notifications-more"), "no more to load");
}

#[gpui_kit::test]
fn load_more_asks_once_while_a_page_is_on_its_way(cx: &mut TestAppContext) {
    let rig = center(
        cx,
        list(vec![row("a", NotificationKind::Mention, true)], true),
    );
    rig.click(cx, "notifications-more");
    rig.with(cx, |center, _, cx| {
        center.update(cx, |center, cx| {
            center.set_list(
                list(vec![row("a", NotificationKind::Mention, true)], true),
                true,
                cx,
            )
        })
    });
    rig.click(cx, "notifications-more");
    assert_eq!(rig.events(), [NotificationEvent::LoadMore]);
}

#[gpui_kit::test]
fn a_failed_or_empty_centre_asks_again(cx: &mut TestAppContext) {
    let rig = center(
        cx,
        NotificationList {
            state: failed(),
            ..NotificationList::default()
        },
    );
    rig.click(cx, "notifications-retry");
    rig.with(cx, |center, _, cx| {
        center.update(cx, |center, cx| {
            center.set_list(list(Vec::new(), false), false, cx)
        })
    });
    rig.click(cx, "notifications-refresh");
    assert_eq!(
        rig.events(),
        [NotificationEvent::Retry, NotificationEvent::Retry]
    );
}

// ---- The page. ----

fn page_rig(
    cx: &mut TestAppContext,
    list: NotificationList,
) -> crate::dms::rig::Rig<page::NotificationsPage, page::NotificationsPageEvent> {
    rig(cx, 900., move |window, cx| {
        let mut page = page::NotificationsPage::new(window, cx);
        page.set_clock(PanelClock::fixed(0), cx);
        page.set_list(list, cx);
        page
    })
}

#[gpui_kit::test]
fn page_emits_the_centres_events(cx: &mut TestAppContext) {
    let rig = page_rig(
        cx,
        list(
            vec![
                row("a", NotificationKind::Mention, false),
                row("b", NotificationKind::Mention, true),
            ],
            true,
        ),
    );
    rig.click(cx, "notification-a");
    rig.click(cx, "notification-read-a");
    rig.click(cx, "notification-dismiss-b");
    rig.click(cx, "notifications-mark-all");
    rig.click(cx, "notifications-more");
    let notification = page::NotificationsPageEvent::Notification;
    assert_eq!(
        rig.events(),
        [
            notification(NotificationEvent::MarkRead { id: "a".into() }),
            notification(NotificationEvent::Open {
                notification_id: "a".into(),
                link: link(),
                parent_message_id: None,
            }),
            notification(NotificationEvent::MarkRead { id: "a".into() }),
            notification(NotificationEvent::Dismiss { id: "b".into() }),
            notification(NotificationEvent::MarkAllRead),
            notification(NotificationEvent::LoadMore),
        ]
    );
}

#[gpui_kit::test]
fn unread_tab_filters_rows(cx: &mut TestAppContext) {
    let rig = page_rig(
        cx,
        list(
            vec![
                row("a", NotificationKind::Mention, false),
                row("b", NotificationKind::Mention, true),
            ],
            false,
        ),
    );
    assert!(rig.has(cx, "notification-a") && rig.has(cx, "notification-b"));
    rig.click(cx, "notifications-tabs-1");
    assert!(rig.has(cx, "notification-a"), "the unread row stays");
    assert!(!rig.has(cx, "notification-b"), "the read row is left out");
    assert!(!rig.has(cx, "notification-read-b"));
    rig.click(cx, "notifications-tabs-0");
    assert!(rig.has(cx, "notification-b"), "All brings it back");
    assert!(rig.events().is_empty(), "the filter changes nothing");
}

// ---- The level menu. ----

#[gpui_kit::test]
fn the_menu_sets_a_level_or_goes_back_to_the_default(cx: &mut TestAppContext) {
    let rig = rig(cx, 800., |_, cx| {
        let mut menu = ChannelNotifyMenu::new(cx);
        menu.set_view(
            ChannelNotifyLevelView {
                state: LoadState::Ready,
                level: None,
                effective: NotifyLevel::Mentions,
            },
            cx,
        );
        menu
    });
    rig.click(cx, "notify-level-button");
    assert!(rig.has(cx, "notify-level-menu"));
    assert!(
        !rig.has(cx, "notify-level-default"),
        "already on the default"
    );
    rig.click(cx, "notify-level-all");
    assert!(!rig.has(cx, "notify-level-menu"), "a choice closes it");
    rig.with(cx, |menu, _, cx| {
        menu.update(cx, |menu, cx| {
            menu.set_view(
                ChannelNotifyLevelView {
                    state: LoadState::Ready,
                    level: Some(NotifyLevel::All),
                    effective: NotifyLevel::All,
                },
                cx,
            )
        })
    });
    rig.click(cx, "notify-level-button");
    rig.click(cx, "notify-level-all");
    rig.click(cx, "notify-level-button");
    rig.click(cx, "notify-level-default");
    assert_eq!(
        rig.events(),
        [
            ChannelNotifyEvent::SetLevel(Some(NotifyLevel::All)),
            ChannelNotifyEvent::SetLevel(None),
        ],
        "choosing the level it already has asks nothing"
    );
}

// ---- The settings section. ----

#[gpui_kit::test]
fn save_sends_the_changes_and_only_when_there_are_some(cx: &mut TestAppContext) {
    let rig = rig(cx, 900., |window, cx| {
        let mut section = NotificationSettingsSection::new(window, cx);
        section.set_view(
            NotificationSettingsView {
                state: LoadState::Ready,
                settings: NotificationSettings::default(),
            },
            window,
            cx,
        );
        section
    });
    assert!(
        !rig.has(cx, "notification-settings-save"),
        "no bar without changes"
    );
    rig.click(cx, "notification-dms");
    rig.click(cx, "notification-level-muted");
    rig.click(cx, "notification-settings-save");
    assert_eq!(
        rig.events(),
        [SettingsEvent::Save(NotificationSettingsPatch {
            dm_notifications: Some(false),
            default_level: Some(NotifyLevel::Muted),
            ..NotificationSettingsPatch::default()
        })]
    );
    rig.click(cx, "notification-settings-discard");
    assert!(!rig.has(cx, "notification-settings-save"), "discarded");
    rig.click(cx, "notification-sound-preview");
    assert_eq!(
        rig.events().last(),
        Some(&SettingsEvent::PreviewSound(NotifySound::Default))
    );
}

#[gpui_kit::test]
fn call_sounds_save_at_once_apart_from_the_form(cx: &mut TestAppContext) {
    // Tall enough for the whole form: the rows sit under the notification sound.
    let rig = crate::dms::rig::rig_sized(cx, 900., 2000., |window, cx| {
        let mut section = NotificationSettingsSection::new(window, cx);
        section.set_view(
            NotificationSettingsView {
                state: LoadState::Ready,
                settings: NotificationSettings::default(),
            },
            window,
            cx,
        );
        section.set_call_sounds(CallSoundsModel::default(), cx);
        section
    });
    assert!(rig.has(cx, "call-sounds"));
    rig.click(cx, "call-sound-mic-muted-on");
    rig.click(cx, "call-sound-share-failed-play");
    assert_eq!(
        rig.events(),
        [
            SettingsEvent::SetCueSound {
                row: CueRow::MicMuted,
                on: false
            },
            SettingsEvent::PreviewCue(CueRow::ShareFailed),
        ]
    );
    // Not the form's: no Save bar for them.
    assert!(!rig.has(cx, "notification-settings-save"));
    let off = rig.with(cx, |section, _, cx| {
        section.read(cx).call_sounds().unwrap().off.clone()
    });
    assert!(off.contains(&CueRow::MicMuted));
}

#[gpui_kit::test]
fn without_call_sounds_the_block_isnt_drawn(cx: &mut TestAppContext) {
    let rig = rig(cx, 900., |window, cx| {
        let mut section = NotificationSettingsSection::new(window, cx);
        section.set_view(
            NotificationSettingsView {
                state: LoadState::Ready,
                settings: NotificationSettings::default(),
            },
            window,
            cx,
        );
        section
    });
    assert!(!rig.has(cx, "call-sounds"));
}

fn settings_rig(
    cx: &mut TestAppContext,
    settings: NotificationSettings,
) -> crate::dms::rig::Rig<NotificationSettingsSection, SettingsEvent> {
    rig(cx, 900., move |window, cx| {
        let mut section = NotificationSettingsSection::new(window, cx);
        section.set_view(
            NotificationSettingsView {
                state: LoadState::Ready,
                settings,
            },
            window,
            cx,
        );
        section
    })
}

#[gpui_kit::test]
fn the_dnd_switch_fills_the_default_hours(cx: &mut TestAppContext) {
    let rig = settings_rig(cx, NotificationSettings::default());
    rig.click(cx, "notification-dnd");
    let (on, start, end) = rig.with(cx, |section, _, cx| {
        let form = section.read(cx).form().clone();
        (form.draft.dnd, form.draft.dnd_start, form.draft.dnd_end)
    });
    assert!(on);
    assert_eq!(start.as_deref(), Some("22:00"));
    assert_eq!(end.as_deref(), Some("08:00"));
    rig.click(cx, "notification-settings-save");
    assert_eq!(
        rig.events(),
        [SettingsEvent::Save(NotificationSettingsPatch {
            dnd: Some(true),
            dnd_start: Some("22:00".into()),
            dnd_end: Some("08:00".into()),
            ..NotificationSettingsPatch::default()
        })]
    );
}

#[gpui_kit::test]
fn a_failed_save_keeps_the_draft_and_shows_the_message(cx: &mut TestAppContext) {
    let rig = settings_rig(cx, NotificationSettings::default());
    rig.click(cx, "notification-dms");
    rig.click(cx, "notification-settings-save");
    assert_eq!(
        rig.events(),
        [SettingsEvent::Save(NotificationSettingsPatch {
            dm_notifications: Some(false),
            ..NotificationSettingsPatch::default()
        })]
    );
    let old = NotificationSettings::default();
    rig.with(cx, |section, window, cx| {
        section.update(cx, |section, cx| {
            section.set_saving(true, cx);
            // Core shows the change at once and takes it back when the server refuses: neither
            // view may replace the draft.
            for dm_notifications in [false, true] {
                let settings = NotificationSettings {
                    dm_notifications,
                    ..old.clone()
                };
                let state = LoadState::Ready;
                section.set_view(NotificationSettingsView { state, settings }, window, cx);
            }
            section.save_finished(
                false,
                NotificationSettingsView {
                    state: LoadState::Ready,
                    settings: old.clone(),
                },
                window,
                cx,
            )
        })
    });
    assert!(rig.has(cx, "notification-settings-bar"), "the bar stays");
    rig.with(cx, |_, window, _| {
        assert!(
            window
                .try_find_by_label("Couldn't save. Try again.")
                .is_some(),
            "the bar says the save failed"
        );
    });
    let (draft, saved) = rig.with(cx, |section, _, cx| {
        let form = section.read(cx).form().clone();
        (form.draft, form.saved)
    });
    assert!(!draft.dm_notifications, "the draft is kept");
    assert!(saved.dm_notifications, "saved comes from the view");

    rig.click(cx, "notification-level-muted");
    rig.with(cx, |_, window, _| {
        assert!(
            window
                .try_find_by_label("Couldn't save. Try again.")
                .is_none(),
            "an edit clears the failure"
        );
    });
}

/// Switched off, saved, and switched back on before the save fails: nothing is left to save.
#[gpui_kit::test]
fn a_failed_save_of_a_change_taken_back_shows_no_bar(cx: &mut TestAppContext) {
    let rig = settings_rig(cx, NotificationSettings::default());
    rig.click(cx, "notification-dms");
    rig.click(cx, "notification-settings-save");
    rig.with(cx, |section, _, cx| {
        section.update(cx, |section, cx| section.set_saving(true, cx))
    });
    rig.click(cx, "notification-dms");
    rig.with(cx, |section, window, cx| {
        section.update(cx, |section, cx| {
            let view = NotificationSettingsView {
                state: LoadState::Ready,
                settings: NotificationSettings::default(),
            };
            section.save_finished(false, view, window, cx)
        })
    });
    assert!(!rig.has(cx, "notification-settings-bar"));
}

#[gpui_kit::test]
fn a_successful_save_clears_the_bar_even_with_the_zone_filled_in(cx: &mut TestAppContext) {
    let rig = settings_rig(cx, NotificationSettings::default());
    rig.with(cx, |section, _, cx| {
        section.update(cx, |section, cx| {
            section.set_local_timezone(Some("Europe/Berlin".into()), cx)
        })
    });
    rig.click(cx, "notification-dnd");
    rig.click(cx, "notification-settings-save");
    let saved = NotificationSettings {
        dnd: true,
        dnd_start: Some("22:00".into()),
        dnd_end: Some("08:00".into()),
        dnd_timezone: Some("Europe/Berlin".into()),
        ..NotificationSettings::default()
    };
    assert_eq!(
        rig.events(),
        [SettingsEvent::Save(NotificationSettingsPatch {
            dnd: Some(true),
            dnd_start: Some("22:00".into()),
            dnd_end: Some("08:00".into()),
            dnd_timezone: Some("Europe/Berlin".into()),
            ..NotificationSettingsPatch::default()
        })]
    );
    rig.with(cx, |section, window, cx| {
        section.update(cx, |section, cx| {
            section.save_finished(
                true,
                NotificationSettingsView {
                    state: LoadState::Ready,
                    settings: saved.clone(),
                },
                window,
                cx,
            )
        })
    });
    assert!(!rig.has(cx, "notification-settings-bar"), "the bar goes");
    let (draft, saved_now) = rig.with(cx, |section, _, cx| {
        let form = section.read(cx).form().clone();
        (form.draft, form.saved)
    });
    assert_eq!(draft, saved);
    assert_eq!(saved_now, saved);
}

#[gpui_kit::test]
fn an_edit_made_while_saving_survives_the_answer(cx: &mut TestAppContext) {
    let rig = settings_rig(cx, NotificationSettings::default());
    rig.click(cx, "notification-dms");
    rig.click(cx, "notification-settings-save");
    rig.with(cx, |section, window, cx| {
        section.update(cx, |section, cx| {
            section.set_saving(true, cx);
            // The optimistic view core sends while the save is on its way is not loaded.
            section.set_view(
                NotificationSettingsView {
                    state: LoadState::Ready,
                    settings: NotificationSettings::default(),
                },
                window,
                cx,
            );
        })
    });
    rig.click(cx, "notification-level-muted");
    let sent = NotificationSettings {
        dm_notifications: false,
        ..NotificationSettings::default()
    };
    rig.with(cx, |section, window, cx| {
        section.update(cx, |section, cx| {
            section.save_finished(
                true,
                NotificationSettingsView {
                    state: LoadState::Ready,
                    settings: sent.clone(),
                },
                window,
                cx,
            )
        })
    });
    let (draft, saved) = rig.with(cx, |section, _, cx| {
        let form = section.read(cx).form().clone();
        (form.draft, form.saved)
    });
    assert_eq!(saved, sent, "the sent change is saved");
    assert_eq!(
        draft,
        NotificationSettings {
            dm_notifications: false,
            default_level: NotifyLevel::Muted,
            ..NotificationSettings::default()
        },
        "the edit made while saving is kept"
    );
    assert!(
        rig.has(cx, "notification-settings-bar"),
        "it is still unsaved"
    );
}

#[gpui_kit::test]
fn the_badge_on_an_avatar_says_its_kind(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let rig = center(
        cx,
        list(vec![row("a", NotificationKind::ThreadReply, false)], false),
    );
    rig.with(cx, |_, window, cx| window.hover("notification-kind-a", cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    let tip = rig.with(cx, |_, window, _| {
        window
            .try_find("tooltip")
            .map(|tip| tip.label().unwrap_or_default().to_owned())
    });
    assert_eq!(tip.as_deref(), Some("Replied in a thread"));
}

#[test]
fn the_friend_request_switch_is_saved_only_where_the_server_has_it() {
    let mut old = SettingsForm::new(NotificationSettings::default());
    assert_eq!(old.draft.friend_requests, None, "no switch to flip");
    old.draft.play_sound = false;
    assert_eq!(old.patch(None).unwrap().friend_requests, None);

    let mut form = SettingsForm::new(NotificationSettings {
        friend_requests: Some(true),
        ..NotificationSettings::default()
    });
    form.draft.friend_requests = Some(false);
    assert_eq!(
        form.patch(None),
        Ok(NotificationSettingsPatch {
            friend_requests: Some(false),
            ..NotificationSettingsPatch::default()
        })
    );
}
