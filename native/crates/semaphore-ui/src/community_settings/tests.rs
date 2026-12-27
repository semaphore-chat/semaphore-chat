//! The checks first, table by table (boundaries, empty, unicode, exactly at and just over each
//! limit), then which tab an op belongs to, then the tabs in a window: what each control sends.

use super::rules::*;
use super::*;
use crate::dms::rig::{Rig, rig};
use crate::panel::PanelClock;
use core::prelude::v1::test;
use gpui_kit::component::IndexPath;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, TestAppContext};
use semaphore_core::model::{AdminActionKind, AdminActionOutcome, AdminActionState};
use semaphore_core::model::{
    AdminOp, ChannelDraft, ChannelKind, ChannelMove, ChannelPreset, ChannelRow, CommunityCaps,
    CommunityPatch, CommunitySettingsView, CustomLinkView, DraftFile, ErrorView, InviteDraft,
    InviteRow, InvitesView, LoadState, MemberList, MemberView, PrivateMemberRow,
    PrivateMembersView, UserView,
};
use std::sync::Arc;
use std::time::Duration;

fn file(mime: &str, bytes: usize) -> DraftFile {
    DraftFile {
        name: "f".into(),
        mime_type: mime.into(),
        bytes: vec![0; bytes],
    }
}

fn error(message: &str) -> ErrorView {
    ErrorView {
        code: "X".into(),
        message: message.into(),
        retryable: false,
        retry_after_ms: None,
    }
}

// ---- Lengths and names. ----

#[test]
fn lengths_count_utf16_units_as_the_web_does() {
    for (text, units) in [
        ("", 0),
        ("abc", 3),
        ("é", 1),
        ("e\u{301}", 2),
        ("\u{1f44d}", 2),
        ("\u{1f44d}\u{1f3fd}", 4),
        ("\u{4e2d}\u{6587}", 2),
    ] {
        assert_eq!(js_len(text), units, "{text:?}");
    }
}

#[test]
fn community_names_need_two_to_a_hundred_characters() {
    let cases: Vec<(String, Result<(), &str>)> = vec![
        ("".into(), Err("Community name is required")),
        ("   ".into(), Err("Community name is required")),
        (
            "a".into(),
            Err("Community name must be at least 2 characters"),
        ),
        (
            " a ".into(),
            Err("Community name must be at least 2 characters"),
        ),
        (
            "é".into(),
            Err("Community name must be at least 2 characters"),
        ),
        ("ab".into(), Ok(())),
        ("\u{1f44d}".into(), Ok(())),
        ("x".repeat(100), Ok(())),
        (format!("  {}  ", "x".repeat(100)), Ok(())),
        (
            "x".repeat(101),
            Err("Community name must be at most 100 characters"),
        ),
        ("\u{1f44d}".repeat(50), Ok(())),
        (
            "\u{1f44d}".repeat(51),
            Err("Community name must be at most 100 characters"),
        ),
    ];
    for (name, want) in cases {
        assert_eq!(
            check_community_name(&name),
            want.map_err(str::to_owned),
            "{name:?}"
        );
    }
}

#[test]
fn descriptions_stop_at_five_hundred() {
    for (text, ok) in [
        (String::new(), true),
        ("x".repeat(500), true),
        (format!(" {} ", "x".repeat(500)), true),
        ("x".repeat(501), false),
        ("\u{1f44d}".repeat(250), true),
        ("\u{1f44d}".repeat(251), false),
    ] {
        assert_eq!(
            check_description(&text).is_ok(),
            ok,
            "{} units",
            js_len(&text)
        );
    }
}

#[test]
fn channel_names_are_required_and_at_most_a_hundred() {
    for (name, ok) in [
        ("".to_owned(), false),
        ("  ".to_owned(), false),
        ("general".to_owned(), true),
        ("x".repeat(100), true),
        ("x".repeat(101), false),
        ("\u{4e2d}".repeat(100), true),
        ("\u{1f389}".repeat(51), false),
    ] {
        assert_eq!(check_channel_name(&name).is_ok(), ok, "{name:?}");
    }
}

#[test]
fn general_cannot_be_deleted() {
    let all = CommunityCaps {
        delete_channel: true,
        ..CommunityCaps::default()
    };
    assert!(!can_delete_channel("general", &all));
    assert!(can_delete_channel("General", &all));
    assert!(can_delete_channel("general-chat", &all));
    assert!(can_delete_channel("staff", &all));
    assert!(!can_delete_channel("staff", &CommunityCaps::default()));
    assert!(!can_delete_channel("general", &CommunityCaps::default()));
}

#[test]
fn group_names_are_letters_digits_hyphens_and_underscores() {
    let pattern = "Group name can only contain letters, numbers, hyphens, and underscores";
    let cases: Vec<(String, Result<(), &str>)> = vec![
        ("".into(), Err("Group name is required")),
        (" ".into(), Err("Group name is required")),
        ("designers".into(), Ok(())),
        ("a".into(), Ok(())),
        ("-_".into(), Ok(())),
        ("Team_2-B".into(), Ok(())),
        ("night owls".into(), Err(pattern)),
        (" designers".into(), Err(pattern)),
        ("a!".into(), Err(pattern)),
        ("équipe".into(), Err(pattern)),
        ("\u{1f44d}".into(), Err(pattern)),
        ("x".repeat(50), Ok(())),
        (
            "x".repeat(51),
            Err("Group name must not exceed 50 characters"),
        ),
    ];
    for (name, want) in cases {
        assert_eq!(
            check_group_name(&name),
            want.map_err(str::to_owned),
            "{name:?}"
        );
    }
}

#[test]
fn emoji_shortcodes_follow_the_web_pattern() {
    for (typed, ok) in [
        ("", false),
        ("a", false),
        ("ab", true),
        ("a1", true),
        ("12", false),
        ("__", false),
        ("_a", true),
        ("AB", false),
        ("Party", false),
        ("a-b", false),
        ("a b", false),
        ("über", false),
        (":party_blob:", true),
        ("  shipit  ", true),
        ("::", false),
    ] {
        assert_eq!(check_emoji_name(typed).is_ok(), ok, "{typed:?}");
    }
    assert!(check_emoji_name(&"a".repeat(32)).is_ok(), "exactly 32");
    assert!(check_emoji_name(&"a".repeat(33)).is_err(), "33");
    assert_eq!(shortcode(" :party: "), "party");
}

#[test]
fn emoji_files_are_small_png_gif_or_webp() {
    for (mime, bytes, ok) in [
        ("image/png", 0, true),
        ("image/png", EMOJI_MAX_BYTES, true),
        ("image/png", EMOJI_MAX_BYTES + 1, false),
        ("image/gif", 1000, true),
        ("image/webp", 1000, true),
        ("image/jpeg", 1000, false),
        ("image/svg+xml", 10, false),
        ("", 10, false),
        ("IMAGE/PNG", 10, false),
    ] {
        assert_eq!(
            check_emoji_file(&file(mime, bytes)).is_ok(),
            ok,
            "{mime} {bytes}"
        );
    }
}

#[test]
fn sound_names_emoji_and_files_follow_the_server() {
    for (name, ok) in [
        ("".to_owned(), false),
        ("   ".to_owned(), false),
        ("Air horn".to_owned(), true),
        ("drum-roll_2".to_owned(), true),
        ("Applause!".to_owned(), false),
        ("café".to_owned(), false),
        ("x".repeat(50), true),
        ("x".repeat(51), false),
        (format!("  {}  ", "x".repeat(50)), true),
    ] {
        assert_eq!(check_sound_name(&name).is_ok(), ok, "{name:?}");
    }
    for (emoji, ok) in [
        ("".to_owned(), true),
        ("\u{1f4ef}".to_owned(), true),
        ("\u{1f44d}".repeat(8), true),
        (format!("{}a", "\u{1f44d}".repeat(8)), false),
        ("\u{1f44d}\u{1f3fd}".repeat(4), true),
        ("\u{1f44d}\u{1f3fd}".repeat(5), false),
        ("x".repeat(16), true),
        ("x".repeat(17), false),
    ] {
        assert_eq!(check_sound_emoji(&emoji).is_ok(), ok, "{emoji:?}");
    }
    for (mime, bytes, ok) in [
        ("audio/mpeg", SOUND_MAX_BYTES, true),
        ("audio/mpeg", SOUND_MAX_BYTES + 1, false),
        ("audio/wav", 10, true),
        ("audio/ogg", 10, true),
        ("audio/webm", 10, true),
        ("audio/aac", 10, true),
        ("audio/flac", 10, false),
        ("video/mp4", 10, false),
        ("", 0, false),
    ] {
        assert_eq!(
            check_sound_file(&file(mime, bytes)).is_ok(),
            ok,
            "{mime} {bytes}"
        );
    }
    assert_eq!(
        check_sound_file(&file("audio/flac", SOUND_MAX_BYTES + 1)),
        Err("Sound is too large. Maximum size is 1MB.".into()),
        "size is said first, as the web does"
    );
}

#[test]
fn a_picked_sound_names_itself_after_its_file() {
    for (file_name, want) in [
        ("applause.mp3".to_owned(), "applause".to_owned()),
        ("a.b.c".to_owned(), "a.b".to_owned()),
        (".hidden".to_owned(), ".hidden".to_owned()),
        ("noext".to_owned(), "noext".to_owned()),
        ("".to_owned(), "".to_owned()),
        (format!("{}.wav", "x".repeat(60)), "x".repeat(50)),
        (
            format!("{}.wav", "\u{1f44d}".repeat(30)),
            "\u{1f44d}".repeat(25),
        ),
        (
            format!("{}é.wav", "x".repeat(49)),
            format!("{}é", "x".repeat(49)),
        ),
        (format!("{}\u{1f44d}.wav", "x".repeat(49)), "x".repeat(49)),
    ] {
        assert_eq!(sound_name_from_file(&file_name), want, "{file_name:?}");
    }
}

#[test]
fn webhook_names_are_one_to_eighty() {
    for (name, ok) in [
        ("".to_owned(), false),
        ("  ".to_owned(), false),
        ("CI Bot".to_owned(), true),
        ("x".repeat(80), true),
        ("x".repeat(81), false),
        ("\u{1f916}".repeat(40), true),
        ("\u{1f916}".repeat(41), false),
    ] {
        assert_eq!(check_webhook_name(&name).is_ok(), ok, "{name:?}");
    }
}

#[test]
fn community_images_are_checked_against_the_server_limit() {
    let max = 1024 * 1024;
    for (mime, bytes, limit, ok) in [
        ("image/png", 10, None, true),
        ("image/jpeg", max, Some(max as u64), true),
        ("image/gif", max + 1, Some(max as u64), false),
        ("image/webp", 50 * max, None, true),
        ("image/bmp", 10, None, false),
        ("application/pdf", 10, Some(max as u64), false),
    ] {
        assert_eq!(
            check_image(&file(mime, bytes), limit).is_ok(),
            ok,
            "{mime} {bytes}"
        );
    }
    assert_eq!(
        check_image(&file("image/png", 3 * max), Some(max as u64)),
        Err("That image is 3 MB; the limit is 1 MB".into())
    );
}

// ---- Invites. ----

#[test]
fn max_uses_is_empty_or_a_whole_number_from_one() {
    let cases: Vec<(&str, Result<Option<u32>, &str>)> = vec![
        ("", Ok(None)),
        ("   ", Ok(None)),
        ("1", Ok(Some(1))),
        (" 25 ", Ok(Some(25))),
        ("007", Ok(Some(7))),
        ("4294967295", Ok(Some(u32::MAX))),
        ("4294967296", Err("Max uses is too large")),
        ("0", Err("Max uses must be at least 1")),
        ("00", Err("Max uses must be at least 1")),
        ("-1", Err("Max uses must be a whole number")),
        ("+3", Err("Max uses must be a whole number")),
        ("1.5", Err("Max uses must be a whole number")),
        ("1e3", Err("Max uses must be a whole number")),
        ("ten", Err("Max uses must be a whole number")),
        ("\u{663}", Err("Max uses must be a whole number")),
        ("1 0", Err("Max uses must be a whole number")),
    ];
    for (typed, want) in cases {
        assert_eq!(
            parse_max_uses(typed),
            want.map_err(str::to_owned),
            "{typed:?}"
        );
    }
}

#[test]
fn expiry_presets_count_from_now() {
    const HOUR: i64 = 3_600_000;
    let now = 1_000_000;
    for (preset, want) in [
        (ExpiryPreset::Never, None),
        (ExpiryPreset::Hour, Some(now + HOUR)),
        (ExpiryPreset::Day, Some(now + 24 * HOUR)),
        (ExpiryPreset::Week, Some(now + 7 * 24 * HOUR)),
        (ExpiryPreset::Month, Some(now + 30 * 24 * HOUR)),
    ] {
        assert_eq!(preset.valid_until(now), want, "{preset:?}");
    }
    assert_eq!(ExpiryPreset::Day.valid_until(i64::MAX - 1), Some(i64::MAX));
}

fn invite(uses: u32, max: Option<u32>, until: Option<i64>, disabled: bool) -> InviteRow {
    InviteRow {
        code: "c".into(),
        uses,
        max_uses: max,
        valid_until_ms: until,
        disabled,
        created_at_ms: 0,
        created_by: None,
        mine: false,
        deletable: true,
    }
}

#[test]
fn an_invite_is_expired_used_up_disabled_or_active() {
    let now = 10_000;
    use InviteStatus::*;
    for (row, want) in [
        (invite(0, None, None, false), Active),
        (invite(9, Some(10), Some(now + 1), false), Active),
        (invite(0, None, Some(now), false), Active),
        (invite(0, None, Some(now - 1), false), Expired),
        (invite(10, Some(10), None, false), MaxedOut),
        (invite(11, Some(10), None, false), MaxedOut),
        (invite(5, Some(0), None, false), Active),
        (invite(0, None, None, true), Disabled),
        (invite(10, Some(10), Some(now - 1), true), Expired),
        (invite(10, Some(10), None, true), MaxedOut),
        (invite(u32::MAX, None, None, false), Active),
    ] {
        assert_eq!(invite_status(&row, now), want, "{row:?}");
    }
    assert_eq!(uses_label(3, Some(10)), "Uses: 3/10");
    assert_eq!(uses_label(3, None), "Uses: 3");
    assert_eq!(uses_label(3, Some(0)), "Uses: 3");
}

#[test]
fn dates_are_written_in_the_users_zone() {
    use crate::messages::TimeFormat;

    // Zone minutes east of UTC, the instant, the local date, and the UTC date.
    let cases = [
        // 2026-11-04 14:59 UTC: 23:59 the same day in +09:00.
        (9 * 60, 1_793_804_340_000, "Nov 4, 2026", "Nov 4, 2026"),
        // 2026-11-04 15:01 UTC: already the 5th in +09:00.
        (9 * 60, 1_793_804_460_000, "Nov 5, 2026", "Nov 4, 2026"),
        // 2026-11-05 07:59 UTC: still the 4th in -08:00.
        (-8 * 60, 1_793_865_540_000, "Nov 4, 2026", "Nov 5, 2026"),
        // 2026-11-05 08:01 UTC: the 5th in -08:00.
        (-8 * 60, 1_793_865_660_000, "Nov 5, 2026", "Nov 5, 2026"),
        // 2026-12-31 15:30 UTC: New Year's Day in +09:00.
        (9 * 60, 1_798_731_000_000, "Jan 1, 2027", "Dec 31, 2026"),
        // 2026-11-05 18:31 UTC: 00:01 the 6th in +05:30.
        (5 * 60 + 30, 1_793_903_460_000, "Nov 6, 2026", "Nov 5, 2026"),
        // 2026-11-05 18:16 UTC: 00:01 the 6th in +05:45.
        (5 * 60 + 45, 1_793_902_560_000, "Nov 6, 2026", "Nov 5, 2026"),
    ];
    for (minutes, ms, local, utc) in cases {
        let zone = jiff::tz::Offset::from_seconds(minutes * 60).expect("a zone");
        let time = TimeFormat {
            zone: Some(zone),
            now: PanelClock::fixed(ms),
        };
        assert_eq!(date_label(&time, ms), local, "{minutes} minutes east");
        assert_eq!(
            TimeFormat::fixed(ms).format_at(ms, "%b %-d, %Y"),
            utc,
            "{minutes} minutes east: the UTC date"
        );
    }
}

#[test]
fn invite_links_use_the_web_hash_route() {
    for (base, want) in [
        (
            "https://chat.example.com",
            "https://chat.example.com/#/join/aB3",
        ),
        (
            "https://chat.example.com/",
            "https://chat.example.com/#/join/aB3",
        ),
        (
            "  https://chat.example.com//  ",
            "https://chat.example.com/#/join/aB3",
        ),
        ("", "/#/join/aB3"),
    ] {
        assert_eq!(invite_url(base, "aB3"), want, "{base:?}");
    }
}

#[test]
fn deleting_needs_the_exact_name() {
    for (typed, name, ok) in [
        ("Northwind", "Northwind", true),
        ("  Northwind  ", "Northwind", true),
        ("northwind", "Northwind", false),
        ("Northwin", "Northwind", false),
        ("", "Northwind", false),
        ("", "", false),
        ("  ", "  ", false),
        ("Café", "Café", true),
        ("Cafe", "Café", false),
        ("Cafe\u{301}", "Caf\u{e9}", false),
        ("\u{1f680} Launch", "\u{1f680} Launch", true),
    ] {
        assert_eq!(
            crate::kit::confirms_phrase(typed, name),
            ok,
            "{typed:?} vs {name:?}"
        );
    }
}

// ---- Tabs and caps. ----

#[test]
fn tabs_lock_without_their_permission() {
    let none = CommunityCaps::default();
    for tab in CommunityTab::ALL {
        let open = matches!(tab, CommunityTab::Overview);
        assert_eq!(tab.locked(&none).is_none(), open, "{tab:?}");
    }
    // Invites needs the community's CREATE_INVITE, as listing them does (#685).
    let inviter = CommunityCaps {
        create_invite: true,
        ..CommunityCaps::default()
    };
    assert!(CommunityTab::Invites.locked(&inviter).is_none());
    let caps = CommunityCaps {
        delete_channel: true,
        read_sounds: true,
        ..CommunityCaps::default()
    };
    assert!(CommunityTab::Channels.locked(&caps).is_none());
    assert!(CommunityTab::Soundboard.locked(&caps).is_none());
    assert_eq!(
        CommunityTab::Members.locked(&caps),
        Some("You need the \u{201c}View members\u{201d} permission".into())
    );
    for private in [
        CommunityCaps {
            add_members: true,
            ..CommunityCaps::default()
        },
        CommunityCaps {
            remove_members: true,
            ..CommunityCaps::default()
        },
    ] {
        assert!(
            CommunityTab::PrivateChannels.locked(&private).is_none(),
            "{private:?}"
        );
    }
    for reader in [
        CommunityCaps {
            timeout: true,
            ..CommunityCaps::default()
        },
        CommunityCaps {
            view_moderation_log: true,
            ..CommunityCaps::default()
        },
    ] {
        assert!(
            CommunityTab::Moderation.locked(&reader).is_none(),
            "{reader:?}"
        );
    }
    assert_eq!(first_open_tab(&none), CommunityTab::Overview);
}

// ---- Each change's own state. ----

fn entry(
    kind: AdminActionKind,
    target: Option<&str>,
    busy: bool,
    error_message: Option<&str>,
) -> AdminActionState {
    AdminActionState {
        action: act(kind, target),
        busy,
        upload: None,
        error: error_message.map(error),
    }
}

fn op_of(actions: Vec<AdminActionState>) -> AdminOp {
    AdminOp {
        busy: actions.iter().any(|state| state.busy),
        actions,
        ..AdminOp::default()
    }
}

#[test]
fn each_change_reads_only_its_own_entry() {
    use AdminActionKind::{DeleteChannel, MoveChannel};
    let op = op_of(vec![
        entry(MoveChannel, Some("a"), false, Some("can't move")),
        entry(DeleteChannel, Some("b"), true, None),
    ]);
    let (move_a, delete_b) = (act(MoveChannel, Some("a")), act(DeleteChannel, Some("b")));
    assert!(running(&op, &delete_b));
    assert!(!running(&op, &move_a));
    assert_eq!(
        failure(&op, &move_a).map(|e| e.message.as_str()),
        Some("can't move")
    );
    assert_eq!(failure(&op, &delete_b), None, "running, not failed");
    assert_eq!(
        failure(&op, &act(MoveChannel, Some("b"))),
        None,
        "another row"
    );
    assert!(!running(&op, &act(DeleteChannel, Some("a"))));
    assert_eq!(running_of(&op, &[DeleteChannel]).count(), 1);
    assert_eq!(running_of(&op, &[MoveChannel]).count(), 0);
    assert_eq!(
        failure_of(&op, &[MoveChannel, DeleteChannel]).map(|(action, _)| action.clone()),
        Some(move_a)
    );
    assert_eq!(failure_of(&op, &[DeleteChannel]), None);
    assert_eq!(failure_of(&AdminOp::default(), &[DeleteChannel]), None);
}

/// An op whose `finished` holds these ends, as (kind, target, seq, error).
fn ended(ends: &[(AdminActionKind, Option<&str>, u64, Option<&str>)]) -> AdminOp {
    AdminOp {
        finished: ends
            .iter()
            .map(|(kind, target, seq, message)| AdminActionOutcome {
                action: act(*kind, *target),
                seq: *seq,
                error: message.map(error),
                merged: false,
            })
            .collect(),
        ..AdminOp::default()
    }
}

#[test]
fn a_change_ends_when_core_records_its_own_end() {
    use AdminActionKind::{AddCustomEmoji as Add, DeleteCustomEmoji as Delete};
    let running = op_of(vec![entry(Add, None, true, None)]);
    let mut running_after_old = running.clone();
    running_after_old.finished = ended(&[(Add, None, 3, Some("old"))]).finished;
    // (op when sent, ops seen in order, outcome after the last)
    let cases: Vec<(&str, AdminOp, Vec<AdminOp>, Outcome)> = vec![
        (
            "not started",
            AdminOp::default(),
            vec![AdminOp::default()],
            Outcome::Waiting,
        ),
        (
            "running",
            AdminOp::default(),
            vec![running.clone()],
            Outcome::Waiting,
        ),
        (
            "start and end in one batch: never seen running",
            AdminOp::default(),
            vec![ended(&[(Add, None, 1, None)])],
            Outcome::Succeeded,
        ),
        (
            "ended after running",
            AdminOp::default(),
            vec![running.clone(), ended(&[(Add, None, 4, None)])],
            Outcome::Succeeded,
        ),
        (
            "failed",
            AdminOp::default(),
            vec![running.clone(), ended(&[(Add, None, 2, Some("no"))])],
            Outcome::Failed,
        ),
        (
            "refused before it was sent",
            AdminOp::default(),
            vec![ended(&[(Add, None, 1, Some("too big"))])],
            Outcome::Failed,
        ),
        (
            "another action ending isn't this one's",
            AdminOp::default(),
            vec![ended(&[(Delete, Some("e1"), 5, None)])],
            Outcome::Waiting,
        ),
        (
            "the same kind on another target isn't this one's",
            AdminOp::default(),
            vec![ended(&[(Add, Some("x"), 5, None)])],
            Outcome::Waiting,
        ),
        (
            "an old failure, sent again: not this one's",
            running_after_old.clone(),
            vec![running_after_old.clone()],
            Outcome::Waiting,
        ),
        (
            "retried after a failure: its own success",
            running_after_old.clone(),
            vec![ended(&[(Add, None, 3, Some("old")), (Add, None, 9, None)])],
            Outcome::Succeeded,
        ),
        (
            "two overlapping: the other's end first, then its own",
            AdminOp::default(),
            vec![
                ended(&[(Delete, Some("e1"), 2, None)]),
                ended(&[(Delete, Some("e1"), 2, None), (Add, None, 3, Some("no"))]),
            ],
            Outcome::Failed,
        ),
    ];
    for (name, before, seen, want) in cases {
        let mut pending = Pending::new(act(Add, None), &before);
        let mut last = Outcome::Waiting;
        for op in &seen {
            last = pending.observe(op);
        }
        assert_eq!(last, want, "{name}");
    }
}

// ---- The tabs in a window. ----

fn caps() -> CommunityCaps {
    CommunityCaps {
        update_community: true,
        delete_community: true,
        create_channel: true,
        update_channel: true,
        delete_channel: true,
        read_members: true,
        add_members: true,
        assign_roles: true,
        kick: true,
        create_invite: true,
        delete_invite: true,
        ..CommunityCaps::default()
    }
}

fn settings() -> CommunitySettingsView {
    CommunitySettingsView {
        state: LoadState::Ready,
        community_id: "c1".into(),
        name: "Northwind".into(),
        description: Some("Makers".into()),
        ..CommunitySettingsView::default()
    }
}

fn overview(cx: &mut TestAppContext, caps: CommunityCaps) -> Rig<OverviewTab, OverviewEvent> {
    rig(cx, 1200., move |window, cx| {
        let mut tab = OverviewTab::new(window, cx);
        tab.set_caps(caps, cx);
        tab.set_view(settings(), window, cx);
        tab
    })
}

#[gpui_kit::test]
fn update_sends_only_what_changed(cx: &mut TestAppContext) {
    let rig = overview(cx, caps());
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| {
            tab.preset(" Northwind Guild ", "Makers", window, cx)
        })
    });
    rig.click(cx, "community-save");
    assert_eq!(
        rig.events(),
        [OverviewEvent::Save {
            patch: Box::new(CommunityPatch {
                name: Some("Northwind Guild".into()),
                ..CommunityPatch::default()
            })
        }]
    );
}

#[gpui_kit::test]
fn an_invalid_or_unchanged_form_sends_nothing(cx: &mut TestAppContext) {
    let rig = overview(cx, caps());
    rig.click(cx, "community-save");
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| {
            tab.preset("N", "Makers", window, cx);
            tab.submit(cx);
        })
    });
    assert!(rig.events().is_empty());
}

#[gpui_kit::test]
fn overview_without_the_right_is_read_only(cx: &mut TestAppContext) {
    let rig = overview(
        cx,
        CommunityCaps {
            update_community: false,
            ..caps()
        },
    );
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| {
            tab.preset("Something else", "", window, cx);
            tab.submit(cx);
        })
    });
    assert!(rig.events().is_empty());
    assert!(rig.has(cx, "community-save-locked"));
}

#[gpui_kit::test]
fn delete_waits_for_the_typed_name(cx: &mut TestAppContext) {
    let rig = overview(cx, caps());
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| tab.open_delete("", window, cx))
    });
    assert!(rig.has(cx, "community-delete-confirm"));
    rig.click(cx, "community-delete-confirm");
    assert!(rig.events().is_empty(), "nothing typed");
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| tab.open_delete("northwind", window, cx))
    });
    rig.click(cx, "community-delete-confirm");
    assert!(rig.events().is_empty(), "wrong case");
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| tab.open_delete("Northwind", window, cx))
    });
    rig.click(cx, "community-delete-confirm");
    assert_eq!(rig.events(), [OverviewEvent::Delete]);
}

#[gpui_kit::test]
fn enter_in_the_delete_field_confirms_once_it_matches(cx: &mut TestAppContext) {
    let rig = overview(cx, caps());
    rig.with(cx, |_, window, _| window.activate_window());
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| tab.open_delete("", window, cx))
    });
    rig.with(cx, |_, _, _| {});
    let mut typing = gpui_kit::VisualTestContext::from_window(rig.window, cx);
    // No click first: focus starts in the field.
    typing.simulate_input("Northwin");
    typing.simulate_keystrokes("enter");
    assert!(rig.events().is_empty(), "not the whole name");
    typing.simulate_input("d");
    // Twice before core says the delete is running.
    typing.simulate_keystrokes("enter enter");
    assert_eq!(rig.events(), [OverviewEvent::Delete]);
}

#[gpui_kit::test]
fn delete_waits_for_a_save_and_its_button_says_so(cx: &mut TestAppContext) {
    let rig = overview(cx, caps());
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| {
            tab.open_delete("Northwind", window, cx);
            let mut saving = settings();
            saving.op = op_of(vec![entry(
                AdminActionKind::UpdateCommunity,
                Some("c1"),
                true,
                None,
            )]);
            tab.set_view(saving, window, cx);
        })
    });
    rig.click(cx, "community-delete-confirm");
    assert!(rig.events().is_empty(), "a save is on its way");
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| tab.set_view(settings(), window, cx))
    });
    rig.click(cx, "community-delete-confirm");
    assert_eq!(rig.events(), [OverviewEvent::Delete]);
}

fn channel(id: &str, kind: ChannelKind, position: i32, private: bool) -> ChannelRow {
    ChannelRow {
        id: id.into(),
        community_id: "c1".into(),
        name: id.into(),
        kind,
        is_private: private,
        position,
        unread_count: 0,
        mention_count: 0,
        voice_users: Vec::new(),
        voice_deafened: Vec::new(),
        voice_server_muted: Vec::new(),
        voice_replays: Vec::new(),
        slowmode_seconds: 30,
        voice_bitrate_kbps: None,
        permissions: None,
        preset: ChannelPreset::Normal,
    }
}

fn channel_rows(staff_slowmode: u32) -> Vec<ChannelRow> {
    let mut staff = channel("staff", ChannelKind::Text, 1, true);
    staff.slowmode_seconds = staff_slowmode;
    vec![
        channel("general", ChannelKind::Text, 0, false),
        staff,
        channel("lounge", ChannelKind::Voice, 2, false),
    ]
}

fn channels_rig(cx: &mut TestAppContext, caps: CommunityCaps) -> Rig<ChannelsTab, ChannelsEvent> {
    rig(cx, 1200., move |window, cx| {
        let mut tab = ChannelsTab::new(window, cx);
        tab.set_caps(caps, cx);
        tab.set_channels(LoadState::Ready, channel_rows(30), cx);
        tab
    })
}

fn pick_slowmode(rig: &Rig<ChannelsTab, ChannelsEvent>, cx: &mut TestAppContext, seconds: u32) {
    rig.with(cx, |view, window, cx| {
        let (select, row, label) = {
            let tab = view.read(cx);
            let select = tab.edit_slowmode_select();
            let Some((row, label)) = tab.edit_slowmode_option(seconds) else {
                panic!("no slow mode choice for {seconds} seconds");
            };
            (select, row, label)
        };
        select.update(cx, |select, cx| {
            select.set_selected_index(Some(IndexPath::default().row(row)), window, cx);
            cx.emit(SelectEvent::Confirm(Some(label)));
        });
    });
}

fn slowmode_disabled(rig: &Rig<ChannelsTab, ChannelsEvent>, cx: &mut TestAppContext) -> bool {
    rig.with(cx, |_, window, _| {
        window
            .find("channel-edit-slowmode")
            .disabled()
            .unwrap_or(false)
    })
}

fn caps_with_private() -> CommunityCaps {
    CommunityCaps {
        manage_channel_permissions: true,
        ..caps()
    }
}

#[gpui_kit::test]
fn channels_move_within_their_group(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    rig.click(cx, "channel-up-general");
    rig.click(cx, "channel-down-lounge");
    assert!(rig.events().is_empty(), "the ends don't move");
    rig.click(cx, "channel-down-general");
    assert_eq!(
        rig.events(),
        [ChannelsEvent::Move {
            channel_id: "general".into(),
            direction: ChannelMove::Down
        }]
    );
    rig.clear();
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            tab.set_op(
                op_of(vec![entry(
                    AdminActionKind::MoveChannel,
                    Some("general"),
                    true,
                    None,
                )]),
                cx,
            )
        })
    });
    rig.click(cx, "channel-up-staff");
    assert!(rig.events().is_empty(), "one move at a time");
}

#[gpui_kit::test]
fn creating_a_channel_closes_its_dialog_once_done(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| {
            tab.open_create(" design ", ChannelKind::Voice, true, window, cx)
        })
    });
    rig.click(cx, "channel-create-submit");
    assert_eq!(
        rig.events(),
        [ChannelsEvent::Create(ChannelDraft {
            name: "design".into(),
            kind: ChannelKind::Voice,
            is_private: true,
            slowmode_seconds: 0,
            voice_bitrate_kbps: None,
        })]
    );
    let create = |busy, message| {
        op_of(vec![entry(
            AdminActionKind::CreateChannel,
            None,
            busy,
            message,
        )])
    };
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| tab.set_op(create(true, None), cx))
    });
    assert!(rig.has(cx, "channel-create-submit"), "open while it runs");
    // Another row's move failing doesn't close or touch it.
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            let mut op = create(true, None);
            op.actions.push(entry(
                AdminActionKind::MoveChannel,
                Some("staff"),
                false,
                Some("no"),
            ));
            tab.set_op(op, cx)
        })
    });
    assert!(rig.has(cx, "channel-create-submit"));
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            tab.set_op(
                ended(&[(AdminActionKind::CreateChannel, None, 7, None)]),
                cx,
            )
        })
    });
    assert!(!rig.has(cx, "channel-create-submit"));
}

#[gpui_kit::test]
fn a_failed_create_keeps_its_dialog_and_says_why(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| {
            tab.open_create("general", ChannelKind::Text, false, window, cx)
        })
    });
    rig.click(cx, "channel-create-submit");
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            tab.set_op(
                op_of(vec![entry(
                    AdminActionKind::CreateChannel,
                    None,
                    false,
                    Some("taken"),
                )]),
                cx,
            )
        })
    });
    assert!(rig.has(cx, "channel-create-submit"));
}

#[gpui_kit::test]
fn editing_renames_and_keeps_the_rest(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    rig.click(cx, "channel-edit-staff");
    assert_eq!(
        rig.events(),
        [ChannelsEvent::OpenEdit {
            channel_id: "staff".into()
        }]
    );
    rig.clear();
    rig.click(cx, "channel-edit-submit");
    assert_eq!(
        rig.events(),
        [ChannelsEvent::Update {
            channel_id: "staff".into(),
            draft: ChannelDraft {
                name: "staff".into(),
                kind: ChannelKind::Text,
                is_private: true,
                slowmode_seconds: 30,
                voice_bitrate_kbps: None,
            }
        }]
    );
}

#[gpui_kit::test]
fn editing_leaves_privacy_to_the_permissions_tab(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps_with_private());
    rig.click(cx, "channel-edit-staff");
    assert!(!rig.has(cx, "channel-edit-private"));
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| tab.set_edit_name("design", window, cx))
    });
    rig.clear();
    rig.click(cx, "channel-edit-submit");
    assert_eq!(
        rig.events(),
        [ChannelsEvent::Update {
            channel_id: "staff".into(),
            draft: ChannelDraft {
                name: "design".into(),
                kind: ChannelKind::Text,
                is_private: true,
                slowmode_seconds: 30,
                voice_bitrate_kbps: None,
            }
        }]
    );
}

#[gpui_kit::test]
fn editing_slowmode_sends_the_picked_seconds(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    rig.click(cx, "channel-edit-staff");
    rig.clear();
    pick_slowmode(&rig, cx, 120);
    let values = rig.with(cx, |view, _, cx| view.read(cx).edit_slowmode_values());
    assert!(
        values.contains(&30),
        "the stored choice stays in the list: {values:?}"
    );
    rig.click(cx, "channel-edit-submit");
    assert_eq!(
        rig.events(),
        [ChannelsEvent::Update {
            channel_id: "staff".into(),
            draft: ChannelDraft {
                name: "staff".into(),
                kind: ChannelKind::Text,
                is_private: true,
                slowmode_seconds: 120,
                voice_bitrate_kbps: None,
            }
        }]
    );
}

#[gpui_kit::test]
fn editing_leaves_slowmode_at_the_stored_seconds(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    rig.click(cx, "channel-edit-staff");
    rig.clear();
    rig.click(cx, "channel-edit-submit");
    assert_eq!(
        rig.events(),
        [ChannelsEvent::Update {
            channel_id: "staff".into(),
            draft: ChannelDraft {
                name: "staff".into(),
                kind: ChannelKind::Text,
                is_private: true,
                slowmode_seconds: 30,
                voice_bitrate_kbps: None,
            }
        }]
    );
}

#[gpui_kit::test]
fn editing_slowmode_follows_stored_until_picked(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    rig.click(cx, "channel-edit-staff");
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            tab.set_channels(LoadState::Ready, channel_rows(60), cx)
        })
    });
    assert_eq!(
        rig.with(cx, |view, _, cx| view.read(cx).edit_slowmode_selected(cx)),
        Some(60),
        "an untouched choice follows the stored value"
    );
    rig.clear();
    rig.click(cx, "channel-edit-submit");
    assert_eq!(
        rig.events(),
        [ChannelsEvent::Update {
            channel_id: "staff".into(),
            draft: ChannelDraft {
                name: "staff".into(),
                kind: ChannelKind::Text,
                is_private: true,
                slowmode_seconds: 60,
                voice_bitrate_kbps: None,
            }
        }]
    );

    let rig = channels_rig(cx, caps());
    rig.click(cx, "channel-edit-staff");
    pick_slowmode(&rig, cx, 120);
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            tab.set_channels(LoadState::Ready, channel_rows(90), cx)
        })
    });
    assert_eq!(
        rig.with(cx, |view, _, cx| view.read(cx).edit_slowmode_selected(cx)),
        Some(120),
        "a picked choice is kept"
    );
    let values = rig.with(cx, |view, _, cx| view.read(cx).edit_slowmode_values());
    assert!(
        values.contains(&90),
        "the refreshed stored value stays in the list: {values:?}"
    );
    rig.clear();
    rig.click(cx, "channel-edit-submit");
    assert_eq!(
        rig.events(),
        [ChannelsEvent::Update {
            channel_id: "staff".into(),
            draft: ChannelDraft {
                name: "staff".into(),
                kind: ChannelKind::Text,
                is_private: true,
                slowmode_seconds: 120,
                voice_bitrate_kbps: None,
            }
        }]
    );
}

#[gpui_kit::test]
fn editing_a_voice_channel_has_no_slowmode_field(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    rig.click(cx, "channel-edit-lounge");
    assert!(!rig.has(cx, "channel-edit-slowmode"));
    rig.clear();
    rig.click(cx, "channel-edit-submit");
    assert_eq!(
        rig.events(),
        [ChannelsEvent::Update {
            channel_id: "lounge".into(),
            draft: ChannelDraft {
                name: "lounge".into(),
                kind: ChannelKind::Voice,
                is_private: false,
                slowmode_seconds: 30,
                voice_bitrate_kbps: None,
            }
        }]
    );
}

#[gpui_kit::test]
fn editing_slowmode_is_disabled_while_saving_or_without_the_right(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    rig.click(cx, "channel-edit-staff");
    assert!(!slowmode_disabled(&rig, cx));
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            tab.set_op(
                op_of(vec![entry(
                    AdminActionKind::UpdateChannel,
                    Some("staff"),
                    true,
                    None,
                )]),
                cx,
            )
        })
    });
    assert!(slowmode_disabled(&rig, cx), "disabled while saving");

    let rig = channels_rig(cx, caps());
    rig.click(cx, "channel-edit-staff");
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            tab.set_caps(
                CommunityCaps {
                    update_channel: false,
                    ..caps()
                },
                cx,
            )
        })
    });
    assert!(slowmode_disabled(&rig, cx), "disabled without the right");
}

#[gpui_kit::test]
fn general_has_no_delete_button(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    assert!(!rig.has(cx, "channel-delete-general"));
    assert!(!rig.has(cx, "channel-delete-general-locked"));
    assert!(rig.has(cx, "channel-delete-staff"));
    // Its other buttons still line up with the rows below.
    let left = |cx: &mut TestAppContext, id: &'static str| {
        rig.with(cx, |_, window, _| window.find(id).bounds().left())
    };
    assert_eq!(
        left(cx, "channel-edit-general"),
        left(cx, "channel-edit-staff")
    );

    let no_rights = channels_rig(cx, CommunityCaps::default());
    assert!(!no_rights.has(cx, "channel-delete-general"));
    assert!(!no_rights.has(cx, "channel-delete-general-locked"));
    assert!(no_rights.has(cx, "channel-delete-staff-locked"));
}

#[gpui_kit::test]
fn deleting_rechecks_the_name_when_confirmed(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    rig.click(cx, "channel-delete-staff");
    assert!(rig.has(cx, "channel-delete-confirm"));
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            let mut renamed = channel("staff", ChannelKind::Text, 1, true);
            renamed.name = "general".into();
            tab.set_channels(
                LoadState::Ready,
                vec![
                    channel("general", ChannelKind::Text, 0, false),
                    renamed,
                    channel("lounge", ChannelKind::Voice, 2, false),
                ],
                cx,
            )
        })
    });
    rig.clear();
    rig.click(cx, "channel-delete-confirm");
    assert!(rig.events().is_empty());
    assert!(!rig.has(cx, "channel-delete-confirm"));
}

#[gpui_kit::test]
fn channel_actions_without_the_right_send_nothing(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, CommunityCaps::default());
    for id in [
        "channel-down-general",
        "channel-edit-general",
        "channel-delete-staff",
        "channel-create",
    ] {
        rig.click(cx, id);
    }
    assert!(rig.events().is_empty());
    assert!(rig.has(cx, "channel-create-locked"));
    assert!(rig.has(cx, "channel-edit-general-locked"));
}

#[gpui_kit::test]
fn deleting_a_channel_asks_first(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    rig.click(cx, "channel-delete-lounge");
    assert!(rig.events().is_empty());
    rig.click(cx, "channel-delete-confirm");
    assert_eq!(
        rig.events(),
        [ChannelsEvent::Delete {
            channel_id: "lounge".into()
        }]
    );
}

fn user(id: &str) -> UserView {
    UserView {
        id: id.into(),
        username: id.into(),
        display_name: None,
        avatar_file_id: None,
    }
}

fn members_rig(cx: &mut TestAppContext, caps: CommunityCaps) -> Rig<MembersTab, MembersEvent> {
    rig(cx, 1200., move |window, cx| {
        let mut tab = MembersTab::new(window, cx);
        tab.set_caps(caps, cx);
        tab.set_me(Some("me".into()), cx);
        tab.set_members(
            Some(MemberList {
                members: ["me", "ana"]
                    .into_iter()
                    .map(|id| MemberView {
                        user: user(id),
                        status: None,
                        online: false,
                        idle: false,
                        display_role: None,
                        colour: None,
                        roles: Vec::new(),
                        joined_at_ms: Some(1_793_491_200_000),
                    })
                    .collect(),
                truncated: false,
                online_total: None,
                online_truncated: false,
            }),
            cx,
        );
        tab
    })
}

fn private_rig(
    cx: &mut TestAppContext,
    caps: CommunityCaps,
) -> Rig<PrivateChannelsTab, PrivateChannelsEvent> {
    rig(cx, 1200., move |window, cx| {
        let mut tab = PrivateChannelsTab::new(window, cx);
        tab.set_caps(caps, cx);
        tab.set_channels(
            LoadState::Ready,
            vec![channel("staff", ChannelKind::Text, 1, true)],
            cx,
        );
        tab.set_members(
            Some(MemberList {
                members: ["me", "ana", "nova"]
                    .into_iter()
                    .map(|id| MemberView {
                        user: user(id),
                        status: None,
                        online: false,
                        idle: false,
                        display_role: None,
                        colour: None,
                        roles: Vec::new(),
                        joined_at_ms: Some(1_793_491_200_000),
                    })
                    .collect(),
                truncated: false,
                online_total: None,
                online_truncated: false,
            }),
            cx,
        );
        tab.set_view(
            PrivateMembersView {
                state: LoadState::Ready,
                channel_id: "staff".into(),
                members: vec![PrivateMemberRow {
                    user: user("ana"),
                    joined_at_ms: 1_793_491_200_000,
                    added_by: None,
                }],
                op: AdminOp::default(),
            },
            cx,
        );
        tab
    })
}

#[gpui_kit::test]
fn private_channel_member_rights_act_separately(cx: &mut TestAppContext) {
    let add_only = private_rig(
        cx,
        CommunityCaps {
            add_members: true,
            ..CommunityCaps::default()
        },
    );
    assert!(add_only.has(cx, "private-add-nova"));
    assert!(add_only.has(cx, "private-remove-ana-locked"));
    add_only.click(cx, "private-remove-ana");
    assert!(add_only.events().is_empty(), "no right to remove");
    add_only.click(cx, "private-add-nova");
    assert_eq!(
        add_only.events(),
        [PrivateChannelsEvent::Add {
            channel_id: "staff".into(),
            user_id: "nova".into(),
        }]
    );

    let remove_only = private_rig(
        cx,
        CommunityCaps {
            remove_members: true,
            ..CommunityCaps::default()
        },
    );
    assert!(!remove_only.has(cx, "private-filter"));
    assert!(!remove_only.has(cx, "private-add-nova"));
    assert!(!remove_only.has(cx, "private-remove-ana-locked"));
    remove_only.click(cx, "private-remove-ana");
    assert!(remove_only.events().is_empty(), "asks first");
    remove_only.click(cx, "private-remove-confirm");
    assert_eq!(
        remove_only.events(),
        [PrivateChannelsEvent::Remove {
            channel_id: "staff".into(),
            user_id: "ana".into(),
        }]
    );
}

#[gpui_kit::test]
fn the_remove_confirm_closes_when_the_right_goes(cx: &mut TestAppContext) {
    let rig = private_rig(
        cx,
        CommunityCaps {
            remove_members: true,
            ..CommunityCaps::default()
        },
    );
    rig.click(cx, "private-remove-ana");
    assert!(rig.has(cx, "private-remove-confirm"));
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| tab.set_caps(CommunityCaps::default(), cx))
    });
    assert!(
        !rig.has(cx, "private-remove-confirm"),
        "the dialog goes with the right"
    );
    assert!(rig.events().is_empty());
}

#[gpui_kit::test]
fn member_rows_open_the_other_lanes_dialogs(cx: &mut TestAppContext) {
    let rig = members_rig(cx, caps());
    rig.click(cx, "member-roles-ana");
    rig.click(cx, "member-moderate-ana");
    rig.click(cx, "member-moderate-me");
    assert_eq!(
        rig.events(),
        [
            MembersEvent::ManageRoles {
                user_id: "ana".into()
            },
            MembersEvent::Moderate {
                user_id: "ana".into()
            },
        ],
        "not on my own row"
    );
    let rig = members_rig(cx, CommunityCaps::default());
    rig.click(cx, "member-roles-ana");
    rig.click(cx, "member-moderate-ana");
    assert!(rig.events().is_empty());
    assert!(rig.has(cx, "members-add-locked"));
}

#[gpui_kit::test]
fn search_waits_for_typing_to_stop_then_adds(cx: &mut TestAppContext) {
    let rig = members_rig(cx, caps());
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            tab.query_changed("no", cx);
            tab.query_changed("nova", cx);
        })
    });
    assert!(rig.events().is_empty());
    cx.executor().advance_clock(Duration::from_millis(350));
    cx.run_until_parked();
    assert_eq!(
        rig.events(),
        [MembersEvent::Search {
            query: "nova".into()
        }]
    );
    rig.clear();
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            tab.set_search_results("nova", Ok(vec![user("nova")]), cx)
        })
    });
    rig.click(cx, "member-add-nova");
    assert_eq!(
        rig.events(),
        [MembersEvent::Add {
            user_id: "nova".into()
        }]
    );
    for op in [
        op_of(vec![entry(
            AdminActionKind::AddMember,
            Some("nova"),
            true,
            None,
        )]),
        ended(&[(AdminActionKind::AddMember, Some("nova"), 1, None)]),
    ] {
        rig.with(cx, |view, _, cx| {
            view.update(cx, |tab, cx| tab.set_op(op, cx))
        });
    }
    rig.clear();
    rig.click(cx, "member-add-nova");
    assert!(rig.events().is_empty(), "added already");
}

fn invites_rig(cx: &mut TestAppContext, caps: CommunityCaps) -> Rig<InvitesTab, InvitesEvent> {
    rig(cx, 1200., move |window, cx| {
        let mut tab = InvitesTab::new(window, cx);
        tab.set_caps(caps, cx);
        tab.set_clock(crate::panel::PanelClock::fixed(1_000), cx);
        tab.set_link_base("https://chat.example.com/", cx);
        tab.set_view(
            InvitesView {
                state: LoadState::Ready,
                community_id: "c1".into(),
                invites: vec![invite(0, None, None, false)],
                ..InvitesView::default()
            },
            cx,
        );
        tab
    })
}

#[gpui_kit::test]
fn an_invite_goes_out_with_its_limit_and_expiry(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, caps());
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| {
            tab.open_create("0", ExpiryPreset::Never, true, window, cx)
        })
    });
    rig.click(cx, "invite-create-submit");
    assert!(rig.events().is_empty(), "0 uses");
    rig.with(cx, |view, window, cx| {
        view.update(cx, |tab, cx| {
            tab.open_create(" 5 ", ExpiryPreset::Never, true, window, cx)
        })
    });
    rig.click(cx, "invite-expiry-hour");
    rig.click(cx, "invite-create-submit");
    assert_eq!(
        rig.events(),
        [InvitesEvent::Create(InviteDraft {
            max_uses: Some(5),
            valid_until_ms: Some(1_000 + 3_600_000),
        })]
    );
}

#[gpui_kit::test]
fn copying_an_invite_puts_its_link_on_the_clipboard(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, caps());
    rig.click(cx, "invite-copy-c");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("https://chat.example.com/#/join/c".into())
    );
    let rig = invites_rig(
        cx,
        CommunityCaps {
            create_invite: false,
            delete_invite: false,
            ..caps()
        },
    );
    rig.click(cx, "invite-create");
    rig.click(cx, "invite-delete-c");
    assert!(rig.events().is_empty());
    assert!(rig.has(cx, "invite-create-locked"));
}

#[gpui_kit::test]
fn the_shell_opens_the_first_tab_these_caps_allow(cx: &mut TestAppContext) {
    let rig: Rig<CommunitySettingsScreen, CommunityShellEvent> = rig(cx, 1200., |window, cx| {
        CommunitySettingsScreen::new("c1", window, cx)
    });
    rig.with(cx, |view, _, cx| {
        view.update(cx, |screen, cx| {
            screen.set_permissions(
                semaphore_core::model::CommunityPermissionsView {
                    state: LoadState::Ready,
                    caps: CommunityCaps {
                        read_members: true,
                        ..CommunityCaps::default()
                    },
                    ..Default::default()
                },
                cx,
            )
        })
    });
    assert_eq!(
        rig.with(cx, |view, _, cx| view.read(cx).tab()),
        CommunityTab::Overview
    );
    rig.click(cx, "community-tab-channels");
    assert!(rig.events().is_empty(), "locked");
    rig.click(cx, "community-tab-members");
    assert_eq!(
        rig.events(),
        [CommunityShellEvent::TabChanged(CommunityTab::Members)]
    );
    assert!(rig.has(cx, "community-members"));
}

#[gpui_kit::test]
fn overlapping_changes_show_on_their_own_rows(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            tab.set_op(
                op_of(vec![
                    entry(
                        AdminActionKind::MoveChannel,
                        Some("general"),
                        false,
                        Some("can't move"),
                    ),
                    entry(AdminActionKind::DeleteChannel, Some("lounge"), true, None),
                ]),
                cx,
            )
        })
    });
    assert!(
        rig.has(cx, "channel-error-general"),
        "the move's failure on its row"
    );
    assert!(
        !rig.has(cx, "channel-error-lounge"),
        "the running delete has no error"
    );
    assert!(!rig.has(cx, "channel-error-staff"));
    assert!(rig.has(cx, "channel-busy-lounge"));
    assert!(!rig.has(cx, "channel-busy-general"));
    rig.click(cx, "channel-delete-lounge");
    assert!(
        !rig.has(cx, "channel-delete-confirm"),
        "already being deleted"
    );
    rig.click(cx, "channel-delete-staff");
    assert!(
        rig.has(cx, "channel-delete-confirm"),
        "other rows still delete"
    );
}

#[test]
fn the_settings_entry_needs_a_change_not_just_reading() {
    let none = CommunityCaps::default();
    assert!(!opens_settings(&none));
    // What the default Member role holds: reading only.
    let reader = CommunityCaps {
        read_members: true,
        read_roles: true,
        read_alias_groups: true,
        read_sounds: true,
        delete_invite: true,
        ..none
    };
    assert!(!opens_settings(&reader));
    type Grant = fn(&mut CommunityCaps);
    let one: [(&str, Grant); 27] = [
        ("update_community", |c| c.update_community = true),
        ("delete_community", |c| c.delete_community = true),
        ("create_channel", |c| c.create_channel = true),
        ("update_channel", |c| c.update_channel = true),
        ("delete_channel", |c| c.delete_channel = true),
        ("manage_channel_permissions", |c| {
            c.manage_channel_permissions = true
        }),
        ("create_role", |c| c.create_role = true),
        ("update_role", |c| c.update_role = true),
        ("delete_role", |c| c.delete_role = true),
        ("assign_roles", |c| c.assign_roles = true),
        ("add_members", |c| c.add_members = true),
        ("remove_members", |c| c.remove_members = true),
        ("create_alias_group", |c| c.create_alias_group = true),
        ("update_alias_group", |c| c.update_alias_group = true),
        ("delete_alias_group", |c| c.delete_alias_group = true),
        ("manage_alias_members", |c| c.manage_alias_members = true),
        ("manage_emoji", |c| c.manage_emoji = true),
        ("create_sound", |c| c.create_sound = true),
        ("delete_sound", |c| c.delete_sound = true),
        ("manage_webhooks", |c| c.manage_webhooks = true),
        ("create_invite", |c| c.create_invite = true),
        ("ban", |c| c.ban = true),
        ("unban", |c| c.unban = true),
        ("kick", |c| c.kick = true),
        ("timeout", |c| c.timeout = true),
        ("view_bans", |c| c.view_bans = true),
        ("view_moderation_log", |c| c.view_moderation_log = true),
    ];
    for (name, set) in one {
        let mut caps = reader;
        set(&mut caps);
        assert!(opens_settings(&caps), "{name}");
    }
}

#[test]
fn grouped_counts_get_thousands_separators() {
    for (n, want) in [
        (0, "0"),
        (999, "999"),
        (1000, "1,000"),
        (4812, "4,812"),
        (1234567, "1,234,567"),
    ] {
        assert_eq!(grouped(n), want);
    }
}

// ---- The custom link. ----

fn custom_link(name: Option<&str>) -> CustomLinkView {
    CustomLinkView {
        state: LoadState::Ready,
        supported: true,
        name: name.map(str::to_owned),
        link: None,
        uses: 0,
        allows_sign_up: false,
    }
}

fn link_view(custom: CustomLinkView, op: AdminOp) -> InvitesView {
    InvitesView {
        state: LoadState::Ready,
        community_id: "c1".into(),
        custom,
        op,
        ..InvitesView::default()
    }
}

fn link_rig(
    cx: &mut TestAppContext,
    caps: CommunityCaps,
    custom: CustomLinkView,
) -> Rig<InvitesTab, InvitesEvent> {
    rig(cx, 1200., move |window, cx| {
        let mut tab = InvitesTab::new(window, cx);
        tab.set_caps(caps, cx);
        tab.set_link_base("https://chat.example.com", cx);
        tab.set_view(link_view(custom, AdminOp::default()), cx);
        tab
    })
}

fn push(rig: &Rig<InvitesTab, InvitesEvent>, cx: &mut TestAppContext, view: InvitesView) {
    rig.with(cx, move |tab, _, cx| {
        tab.update(cx, |tab, cx| tab.set_view(view, cx))
    });
}

/// The change ended: `code` is the server's refusal.
fn link_ended(kind: AdminActionKind, seq: u64, code: Option<&str>) -> AdminOp {
    let error = code.map(|code| ErrorView {
        code: code.into(),
        ..error("refused")
    });
    let actions = match &error {
        Some(error) => vec![AdminActionState {
            action: act(kind, None),
            busy: false,
            upload: None,
            error: Some(error.clone()),
        }],
        None => Vec::new(),
    };
    AdminOp {
        actions,
        finished: vec![AdminActionOutcome {
            action: act(kind, None),
            seq,
            error,
            merged: false,
        }],
        ..AdminOp::default()
    }
}

fn type_keys(rig: &Rig<InvitesTab, InvitesEvent>, cx: &mut TestAppContext, keys: &str) {
    let keys = keys.to_owned();
    rig.with(cx, move |_, window, cx| window.input(&keys, cx));
}

fn typed(rig: &Rig<InvitesTab, InvitesEvent>, cx: &mut TestAppContext) -> (String, usize) {
    rig.with(cx, |tab, _, cx| tab.read(cx).link_name(cx))
}

#[gpui_kit::test]
fn the_custom_link_card_shows_what_this_user_may_have(cx: &mut TestAppContext) {
    let may_edit = caps();
    let inviter = CommunityCaps {
        update_community: false,
        ..caps()
    };
    let outsider = CommunityCaps {
        create_invite: false,
        ..caps()
    };
    let old_server = CustomLinkView {
        supported: false,
        ..custom_link(None)
    };
    let failed = CustomLinkView {
        state: LoadState::Failed {
            error: error("boom"),
        },
        ..CustomLinkView::default()
    };
    let loading = CustomLinkView::default();
    // (caps, view, set, copy, change and off, loading, failed)
    for (caps, view, set, copy, edit, waiting, broke) in [
        (
            may_edit,
            custom_link(None),
            true,
            false,
            false,
            false,
            false,
        ),
        (
            may_edit,
            custom_link(Some("ours")),
            false,
            true,
            true,
            false,
            false,
        ),
        (
            inviter,
            custom_link(None),
            false,
            false,
            false,
            false,
            false,
        ),
        (
            inviter,
            custom_link(Some("ours")),
            false,
            true,
            false,
            false,
            false,
        ),
        (
            outsider,
            custom_link(Some("ours")),
            false,
            false,
            false,
            false,
            false,
        ),
        (may_edit, old_server, false, false, false, false, false),
        (may_edit, loading, false, false, false, true, false),
        (inviter, failed, false, false, false, false, true),
    ] {
        let rig = link_rig(cx, caps, view.clone());
        let shows = |cx: &mut TestAppContext, id: &str| rig.has(cx, id);
        assert_eq!(shows(cx, "custom-link-set"), set, "{view:?}");
        assert_eq!(shows(cx, "custom-link-copy"), copy, "{view:?}");
        assert_eq!(shows(cx, "custom-link-change"), edit, "{view:?}");
        assert_eq!(shows(cx, "custom-link-off"), edit, "{view:?}");
        assert_eq!(shows(cx, "custom-link-loading"), waiting, "{view:?}");
        assert_eq!(shows(cx, "custom-link-failed"), broke, "{view:?}");
    }
}

#[gpui_kit::test]
fn a_new_name_is_lower_case_checked_sent_once_and_kept_when_taken(cx: &mut TestAppContext) {
    let rig = link_rig(cx, caps(), custom_link(None));
    rig.click(cx, "custom-link-set");
    // Focus is in the field; an unchanged (empty) name sends nothing.
    rig.click(cx, "custom-link-save");
    assert!(rig.events().is_empty());
    rig.click(cx, "custom-link-name");
    type_keys(&rig, cx, "AB");
    assert_eq!(typed(&rig, cx), ("ab".to_owned(), 2));
    rig.click(cx, "custom-link-save");
    assert!(rig.events().is_empty(), "too short");
    rig.click(cx, "custom-link-name");
    type_keys(&rig, cx, "c");
    rig.click(cx, "custom-link-save");
    rig.click(cx, "custom-link-save");
    rig.with(cx, |tab, _, cx| tab.update(cx, |tab, cx| tab.save_link(cx)));
    assert_eq!(rig.events(), [InvitesEvent::SetLink { name: "abc".into() }]);
    // Saving: the field takes no typing, and neither Cancel nor Escape drops the dialog.
    rig.click(cx, "custom-link-name");
    type_keys(&rig, cx, "d");
    assert_eq!(typed(&rig, cx).0, "abc");
    rig.click(cx, "custom-link-cancel");
    cx.simulate_keystrokes(rig.window, "escape");
    assert!(rig.has(cx, "custom-link-save"));
    let taken = link_ended(AdminActionKind::SetCustomLink, 1, Some("CUSTOM_LINK_TAKEN"));
    push(&rig, cx, link_view(custom_link(None), taken));
    assert!(rig.has(cx, "custom-link-save"), "stays open");
    assert_eq!(typed(&rig, cx).0, "abc", "with what was typed");
    assert_eq!(
        field_message(&rig, cx).as_deref(),
        Some(semaphore_core::wording::CUSTOM_LINK_TAKEN)
    );
    assert!(!rig.has(cx, "custom-link-save-failed"), "said on the field");
    // Another try that fails otherwise, then one that saves.
    rig.clear();
    rig.click(cx, "custom-link-save");
    let broke = link_ended(AdminActionKind::SetCustomLink, 2, Some("INTERNAL"));
    push(&rig, cx, link_view(custom_link(None), broke));
    assert!(rig.has(cx, "custom-link-save-failed"));
    rig.click(cx, "custom-link-save");
    let saved = link_ended(AdminActionKind::SetCustomLink, 3, None);
    push(&rig, cx, link_view(custom_link(Some("abc")), saved));
    assert!(!rig.has(cx, "custom-link-save"));
    assert_eq!(rig.events().last(), Some(&InvitesEvent::LinkSaved));
}

#[gpui_kit::test]
fn a_capital_typed_in_the_middle_leaves_the_cursor_there(cx: &mut TestAppContext) {
    let rig = link_rig(cx, caps(), custom_link(Some("abcd")));
    rig.click(cx, "custom-link-change");
    rig.click(cx, "custom-link-name");
    cx.simulate_keystrokes(rig.window, "home right right");
    type_keys(&rig, cx, "X");
    assert_eq!(typed(&rig, cx), ("abxcd".to_owned(), 3));
    type_keys(&rig, cx, "Y");
    assert_eq!(typed(&rig, cx), ("abxycd".to_owned(), 4));
}

#[gpui_kit::test]
fn an_open_dialog_keeps_its_words_and_closes_when_the_right_goes(cx: &mut TestAppContext) {
    let rig = link_rig(cx, caps(), custom_link(Some("ours")));
    rig.click(cx, "custom-link-change");
    rig.click(cx, "custom-link-name");
    type_keys(&rig, cx, "2");
    // Somebody else changed the link meanwhile: the card moves, the typed text doesn't.
    push(
        &rig,
        cx,
        link_view(custom_link(Some("theirs")), AdminOp::default()),
    );
    assert_eq!(typed(&rig, cx).0, "ours2");
    assert!(rig.has(cx, "custom-link-save"));
    rig.with(cx, |tab, _, cx| {
        tab.update(cx, |tab, cx| {
            tab.set_caps(
                CommunityCaps {
                    update_community: false,
                    ..caps()
                },
                cx,
            )
        })
    });
    assert!(!rig.has(cx, "custom-link-save"));
    assert!(!rig.has(cx, "custom-link-change"));
    assert!(rig.events().is_empty());
}

/// What the name field says under itself.
fn field_message(rig: &Rig<InvitesTab, InvitesEvent>, cx: &mut TestAppContext) -> Option<String> {
    rig.with(cx, |_, window, _| {
        let id = ElementId::NamedChild(Arc::new("custom-link-name".into()), "message".into());
        window.find(id).label().map(str::to_owned)
    })
}

#[gpui_kit::test]
fn save_says_it_is_saving_while_an_earlier_save_runs(cx: &mut TestAppContext) {
    let rig = link_rig(cx, caps(), custom_link(Some("ours")));
    // As on reopening the settings before the answer is in.
    let running = op_of(vec![entry(
        AdminActionKind::SetCustomLink,
        None,
        true,
        None,
    )]);
    push(&rig, cx, link_view(custom_link(Some("ours")), running));
    rig.click(cx, "custom-link-change");
    rig.click(cx, "custom-link-name");
    type_keys(&rig, cx, "2");
    let said = rig.with(cx, |_, window, _| {
        window
            .find("custom-link-save")
            .description()
            .map(str::to_owned)
    });
    assert_eq!(said.as_deref(), Some("busy"));
}

#[gpui_kit::test]
fn a_failed_read_of_the_roles_leaves_the_link_dialog_and_card(cx: &mut TestAppContext) {
    let rig: Rig<CommunitySettingsScreen, CommunityShellEvent> = rig(cx, 1200., |window, cx| {
        CommunitySettingsScreen::new("c1", window, cx)
    });
    let permissions =
        |state: LoadState, caps: CommunityCaps| semaphore_core::model::CommunityPermissionsView {
            state,
            caps,
            ..Default::default()
        };
    let set = |cx: &mut TestAppContext, view: semaphore_core::model::CommunityPermissionsView| {
        rig.with(cx, move |screen, _, cx| {
            screen.update(cx, |screen, cx| screen.set_permissions(view, cx))
        });
    };
    set(cx, permissions(LoadState::Ready, caps()));
    rig.with(cx, |screen, _, cx| {
        screen.update(cx, |screen, cx| {
            screen.invites.update(cx, |tab, cx| {
                tab.set_view(link_view(custom_link(Some("ours")), AdminOp::default()), cx)
            })
        })
    });
    rig.click(cx, "community-tab-invites");
    rig.click(cx, "custom-link-change");
    rig.click(cx, "custom-link-name");
    rig.with(cx, |_, window, cx| window.input("2", cx));
    let failed = LoadState::Failed {
        error: error("boom"),
    };
    set(cx, permissions(failed, CommunityCaps::default()));
    assert!(rig.has(cx, "custom-link-save"), "the dialog");
    assert!(rig.has(cx, "custom-link-change"), "the card");
    let typed = rig.with(cx, |screen, _, cx| {
        screen.read(cx).invites.read(cx).link_name(cx).0
    });
    assert_eq!(typed, "ours2");
    let lacking = CommunityCaps {
        update_community: false,
        ..caps()
    };
    set(cx, permissions(LoadState::Ready, lacking));
    assert!(!rig.has(cx, "custom-link-save"));
}

#[gpui_kit::test]
fn turning_off_asks_first_and_stays_open_when_it_fails(cx: &mut TestAppContext) {
    let rig = link_rig(cx, caps(), custom_link(Some("ours")));
    rig.click(cx, "custom-link-off");
    assert!(rig.events().is_empty(), "asks first");
    rig.click(cx, "custom-link-off-cancel");
    assert!(!rig.has(cx, "custom-link-off-confirm"));
    rig.click(cx, "custom-link-off");
    rig.click(cx, "custom-link-off-confirm");
    rig.click(cx, "custom-link-off-confirm");
    assert_eq!(rig.events(), [InvitesEvent::RemoveLink]);
    let broke = link_ended(AdminActionKind::RemoveCustomLink, 1, Some("INTERNAL"));
    push(&rig, cx, link_view(custom_link(Some("ours")), broke));
    assert!(rig.has(cx, "custom-link-off-confirm"));
    rig.click(cx, "custom-link-off-confirm");
    let gone = link_ended(AdminActionKind::RemoveCustomLink, 2, None);
    push(&rig, cx, link_view(custom_link(None), gone));
    assert!(!rig.has(cx, "custom-link-off-confirm"));
    assert_eq!(rig.events().last(), Some(&InvitesEvent::LinkTurnedOff));
}

#[gpui_kit::test]
fn the_custom_link_is_copied_and_a_failed_read_is_asked_again(cx: &mut TestAppContext) {
    let rig = link_rig(cx, caps(), custom_link(Some("ours")));
    rig.click(cx, "custom-link-copy");
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("https://chat.example.com/#/join/ours".into())
    );
    assert!(rig.events().is_empty());
    let failed = CustomLinkView {
        state: LoadState::Failed {
            error: error("boom"),
        },
        ..CustomLinkView::default()
    };
    push(&rig, cx, link_view(failed, AdminOp::default()));
    rig.click(cx, "custom-link-failed-alert-action");
    assert_eq!(rig.events(), [InvitesEvent::Retry]);
}

fn voice_rows(kbps: Option<u32>) -> Vec<ChannelRow> {
    let mut rows = channel_rows(30);
    for row in &mut rows {
        if row.kind == ChannelKind::Voice {
            row.voice_bitrate_kbps = kbps;
        }
    }
    rows
}

#[gpui_kit::test]
fn a_voice_channels_bitrate_shows_only_where_the_server_has_it(cx: &mut TestAppContext) {
    let rig = channels_rig(cx, caps());
    let voice = voice_rows(Some(72))
        .into_iter()
        .find(|row| row.kind == ChannelKind::Voice)
        .expect("a voice channel")
        .id;
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| {
            tab.set_channels(LoadState::Ready, voice_rows(Some(72)), cx);
        })
    });
    let row: &'static str = Box::leak(format!("channel-edit-{voice}").into_boxed_str());
    rig.click(cx, row);
    assert!(!rig.has(cx, "channel-edit-bitrate"), "an older server");
    rig.with(cx, |view, _, cx| {
        view.update(cx, |tab, cx| tab.set_bitrate_supported(true, cx))
    });
    assert!(rig.has(cx, "channel-edit-bitrate"));
    rig.clear();
    rig.click(cx, "channel-edit-submit");
    let events = rig.events();
    let [ChannelsEvent::Update { draft, .. }] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert_eq!(draft.voice_bitrate_kbps, Some(72), "untouched");
}
