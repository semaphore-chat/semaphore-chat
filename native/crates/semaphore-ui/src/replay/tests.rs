//! The replay views' rules (the buffer's status, how a clip reads), then the views in a window: what each press emits.

use super::model::*;
use super::*;
use crate::dms::rig::{rig, rig_sized};
use crate::messages::TimeFormat;
use crate::panel::PanelClock;
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
use semaphore_core::model::{
    Clip, ClipsView, ErrorView, LoadState, ReplayMinutes, ReplaySessionView, ReplaySnapshot,
    ReplaySnapshotResult, ReplayState, ReplayTrim, ShareVideoFormat,
};
use semaphore_core::trimmer::End;
use std::time::Duration;

fn session(seconds: u32) -> ReplaySessionView {
    ReplaySessionView {
        state: LoadState::Ready,
        active: true,
        total_seconds: seconds,
        ..ReplaySessionView::default()
    }
}

/// A ready preview snapshot, as the dialog's owner hands it back.
fn ready_snapshot(id: &str, seconds: u32) -> Result<ReplaySnapshotResult, String> {
    Ok(ReplaySnapshotResult::Ready {
        snapshot: ReplaySnapshot {
            snapshot_id: id.into(),
            duration_seconds: seconds,
            start_ms: 0,
        },
    })
}

fn recording() -> ReplayState {
    ReplayState::Recording {
        session_id: "s".into(),
    }
}

// ---- Presets and the buffer's status. ----

#[test]
fn the_status_follows_the_buffer_and_only_recording_can_capture() {
    let ready = session(42);
    assert_eq!(
        buffer_status(&ReplayState::Off, &ready, Duration::ZERO),
        BufferStatus::NotRecording
    );
    assert_eq!(
        buffer_status(&ReplayState::Starting, &ready, Duration::ZERO),
        BufferStatus::Starting
    );
    assert_eq!(
        buffer_status(&recording(), &session(0), Duration::ZERO),
        BufferStatus::WarmingUp
    );
    assert_eq!(
        buffer_status(&recording(), &ready, Duration::ZERO),
        BufferStatus::Recording { seconds: Some(42) }
    );
    assert_eq!(
        buffer_status(&recording(), &ReplaySessionView::default(), Duration::ZERO),
        BufferStatus::Recording { seconds: None },
        "still loading"
    );
    let failed = buffer_status(
        &ReplayState::Failed {
            message: "boom".into(),
        },
        &ready,
        Duration::ZERO,
    );
    assert!(failed.line().contains("boom"));
    assert!(!failed.can_capture());
    assert!(!BufferStatus::WarmingUp.can_capture());
    assert!(!BufferStatus::NotRecording.can_capture());
    assert!(BufferStatus::Recording { seconds: None }.can_capture());
    assert_eq!(
        BufferStatus::Recording { seconds: Some(252) }.line(),
        "Recording. 4:12 kept."
    );
}

/// A share whose H.264 encoder failed shows a failed status, with the size and frame rate to
/// lower, and Capture stays disabled whatever the server's buffer says.
#[test]
fn a_share_the_encoder_could_not_encode_cannot_be_captured() {
    let ready = session(42);
    let format = ShareVideoFormat {
        width: 5120,
        height: 1440,
        fps: 60,
    };
    let status = buffer_status(
        &ReplayState::Unsupported {
            format: Some(format),
        },
        &ready,
        Duration::ZERO,
    );
    assert_eq!(
        status,
        BufferStatus::CantRecord {
            format: Some(format)
        }
    );
    assert_eq!(
        status.line(),
        "Replay can't record this share: your video encoder couldn't handle 5120x1440 at 60 fps. \
         Lower the screen share resolution or frame rate in Settings \u{2192} Voice & video, \
         then share again."
    );
    assert!(!status.can_capture());
    // No size from the engine: the same sentence without the numbers.
    let unknown = buffer_status(
        &ReplayState::Unsupported { format: None },
        &ready,
        Duration::ZERO,
    );
    assert_eq!(
        unknown.line(),
        "Replay can't record this share: your video encoder couldn't handle it. Lower the screen \
         share resolution or frame rate in Settings \u{2192} Voice & video, then share again."
    );
    assert!(!unknown.can_capture());
}

#[test]
fn the_buffer_line_counts_up_between_session_views() {
    let status = buffer_status(&recording(), &session(42), Duration::from_secs(7));
    assert_eq!(status, BufferStatus::Recording { seconds: Some(49) });
    assert_eq!(status.line(), "Recording. 0:49 kept.");
}

#[test]
fn the_count_stops_forty_seconds_ahead_of_the_last_session_view() {
    for elapsed in [40, 41, 400] {
        assert_eq!(
            buffer_status(&recording(), &session(42), Duration::from_secs(elapsed)),
            BufferStatus::Recording { seconds: Some(82) },
            "after {elapsed} s"
        );
    }
}

#[test]
fn the_count_waits_for_a_recording_with_something_buffered() {
    let elapsed = Duration::from_secs(30);
    assert_eq!(
        buffer_status(&ReplayState::Off, &session(42), elapsed),
        BufferStatus::NotRecording
    );
    assert_eq!(
        buffer_status(&ReplayState::Starting, &session(42), elapsed),
        BufferStatus::Starting
    );
    assert_eq!(
        buffer_status(&recording(), &session(0), elapsed),
        BufferStatus::WarmingUp
    );
    assert_eq!(
        buffer_status(&recording(), &ReplaySessionView::default(), elapsed),
        BufferStatus::Recording { seconds: None },
        "still loading"
    );
}

#[test]
fn clocks_are_minutes_then_hours() {
    assert_eq!(clock(0), "0:00");
    assert_eq!(clock(61), "1:01");
    assert_eq!(clock(1500), "25:00");
    assert_eq!(clock(3725), "1:02:05");
}

#[test]
fn capture_times_are_written_in_the_users_zone() {
    use crate::messages::TimeFormat;

    // Zone minutes east of UTC, the instant, the local time, and the UTC time.
    let cases = [
        (
            9 * 60,
            1_793_804_340_000,
            "Nov 4, 2026 11:59 PM",
            "Nov 4, 2026 2:59 PM",
        ),
        (
            9 * 60,
            1_793_804_460_000,
            "Nov 5, 2026 12:01 AM",
            "Nov 4, 2026 3:01 PM",
        ),
        (
            -8 * 60,
            1_793_865_540_000,
            "Nov 4, 2026 11:59 PM",
            "Nov 5, 2026 7:59 AM",
        ),
        (
            -8 * 60,
            1_793_865_660_000,
            "Nov 5, 2026 12:01 AM",
            "Nov 5, 2026 8:01 AM",
        ),
        // 2026-12-31 15:30 UTC: New Year's Day in +09:00.
        (
            9 * 60,
            1_798_731_000_000,
            "Jan 1, 2027 12:30 AM",
            "Dec 31, 2026 3:30 PM",
        ),
        // 2026-11-05 18:31 UTC: 00:01 the 6th in +05:30.
        (
            5 * 60 + 30,
            1_793_903_460_000,
            "Nov 6, 2026 12:01 AM",
            "Nov 5, 2026 6:31 PM",
        ),
        // 2026-11-05 18:16 UTC: 00:01 the 6th in +05:45.
        (
            5 * 60 + 45,
            1_793_902_560_000,
            "Nov 6, 2026 12:01 AM",
            "Nov 5, 2026 6:16 PM",
        ),
    ];
    for (minutes, ms, local, utc) in cases {
        let zone = jiff::tz::Offset::from_seconds(minutes * 60).expect("a zone");
        let time = TimeFormat {
            zone: Some(zone),
            now: PanelClock::fixed(ms),
        };
        assert_eq!(captured_at(&time, ms), local, "{minutes} minutes east");
        assert_eq!(
            TimeFormat::fixed(ms).format_at(ms, "%b %-d, %Y %-I:%M %p"),
            utc,
            "{minutes} minutes east: the UTC time"
        );
    }
}

// ---- The trim. ----

// ---- Clips. ----

fn clip(id: &str, public: bool) -> Clip {
    Clip {
        id: id.into(),
        file_id: format!("f-{id}"),
        channel_id: None,
        duration_seconds: 60,
        is_public: public,
        captured_at_ms: 0,
        download_url: String::new(),
        size_bytes: 1000,
        filename: format!("{id}.mp4"),
        mime_type: "video/mp4".into(),
        has_thumbnail: false,
        name: None,
    }
}

#[test]
fn a_clip_plays_as_its_own_type_and_counts_read_well() {
    let attachment = clip_attachment(&clip("a", true));
    assert_eq!(attachment.mime_type, "video/mp4");
    assert_eq!(attachment.file_id, "f-a");
    assert!(crate::player::Players::plays(&attachment));
    assert_eq!(public_count(1), "1 public clip");
    assert_eq!(public_count(3), "3 public clips");
}

// ---- The views. ----

fn ready(clips: Vec<Clip>) -> ClipsView {
    ClipsView {
        state: LoadState::Ready,
        clips,
        ..ClipsView::default()
    }
}

fn go_label(
    rig: &crate::dms::rig::Rig<CaptureReplayDialog, CaptureEvent>,
    cx: &mut TestAppContext,
) -> String {
    use gpui_kit::test::TestWindowExt as _;
    rig.with(cx, |_, window, _| {
        window
            .find("capture-go")
            .label()
            .map(str::to_owned)
            .unwrap_or_default()
    })
}

#[gpui_kit::test]
fn a_failed_preview_leaves_the_server_the_last_minute_or_five(cx: &mut TestAppContext) {
    let rig = rig_sized(cx, 1000., 1400., CaptureReplayDialog::new);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_state(recording(), session(400), cx);
            let generation = dialog.trim().read(cx).pending_snapshot().unwrap();
            dialog.set_snapshot(generation, Err("No preview.".into()), cx);
        })
    });
    for (preset, label, minutes) in [
        (None, "Capture 1 min", ReplayMinutes::One),
        (Some(ReplayMinutes::Five), "Capture", ReplayMinutes::Five),
    ] {
        if let Some(preset) = preset {
            rig.with(cx, move |dialog, _, cx| {
                dialog.update(cx, |dialog, cx| dialog.set_minutes(preset, cx))
            });
        }
        assert_eq!(go_label(&rig, cx), label);
        rig.clear();
        rig.click(cx, "capture-go");
        assert_eq!(
            rig.events(),
            [CaptureEvent::Capture(CaptureRequest {
                minutes,
                trim: None,
                destination: ClipDestination::Library,
                snapshot_id: None,
                name: None,
            })]
        );
    }
}

#[gpui_kit::test]
fn a_clip_without_its_snapshot_is_not_swapped_for_another_part(cx: &mut TestAppContext) {
    let rig = rig_sized(cx, 1000., 1400., CaptureReplayDialog::new);
    let answer = |cx: &mut TestAppContext, result: Result<ReplaySnapshotResult, String>| {
        rig.with(cx, |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| {
                let generation = dialog.trim().read(cx).pending_snapshot().unwrap();
                dialog.set_snapshot(generation, result, cx);
            })
        })
    };
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_state(recording(), session(400), cx)
        })
    });
    answer(cx, ready_snapshot("snap-1", 400));
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| dialog.snapshot_gone(cx))
    });
    let refused = |cx: &mut TestAppContext| {
        rig.clear();
        rig.click(cx, "capture-go");
        assert!(rig.has(cx, "replay-capture-alert-4"), "it says why");
        rig.events()
    };
    // The new one is on its way: nothing is sent, and nothing more is asked.
    assert!(refused(cx).is_empty());
    // It failed: nothing is sent, and it is asked for again.
    answer(cx, Err("No preview.".into()));
    let events = refused(cx);
    assert!(
        matches!(events[..], [CaptureEvent::NeedSnapshot(_)]),
        "{events:?}"
    );
}

#[gpui_kit::test]
fn a_local_replay_with_no_preview_captures_the_last_thirty_seconds(cx: &mut TestAppContext) {
    let rig = rig_sized(cx, 1000., 1400., CaptureReplayDialog::new);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_local(cx);
            dialog.set_local_buffer("local-a".into(), 400, false, cx);
            let generation = dialog.trim().read(cx).pending_snapshot().unwrap();
            dialog.set_snapshot(generation, Err("No preview.".into()), cx);
        })
    });
    rig.clear();
    rig.click(cx, "capture-go");
    assert!(
        matches!(
            rig.events()[..],
            [CaptureEvent::Capture(CaptureRequest { trim: None, .. })]
        ),
        "{:?}",
        rig.events()
    );
    assert_eq!(
        rig.with(cx, |dialog, _, cx| dialog.read(cx).last_seconds(cx)),
        30
    );
}

#[gpui_kit::test]
fn capture_sends_the_last_length_or_the_clip(cx: &mut TestAppContext) {
    let rig = rig(cx, 1000., CaptureReplayDialog::new);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_state(recording(), session(252), cx)
        })
    });
    // Before the preview is in: the server cuts whole minutes, so it is the last one.
    assert_eq!(go_label(&rig, cx), "Capture 1 min");
    rig.clear();
    rig.click(cx, "capture-go");
    assert_eq!(
        rig.events(),
        [CaptureEvent::Capture(CaptureRequest {
            minutes: ReplayMinutes::One,
            trim: None,
            destination: ClipDestination::Library,
            snapshot_id: None,
            name: None,
        })]
    );
    rig.clear();
    rig.with(cx, |dialog, _, cx| {
        let trim = dialog.read(cx).trim().clone();
        let generation = trim
            .read(cx)
            .pending_snapshot()
            .expect("a snapshot asked for");
        trim.update(cx, |trim, cx| {
            trim.set_snapshot(generation, ready_snapshot("snap-1", 252), cx)
        });
        trim.update(cx, |trim, cx| trim.set_handle(End::Start, 10.4, cx));
    });
    rig.clear();
    rig.click(cx, "capture-go");
    assert_eq!(
        rig.events(),
        [CaptureEvent::Capture(CaptureRequest {
            minutes: ReplayMinutes::Five,
            trim: Some(ReplayTrim {
                start_ms: 10_400,
                end_ms: 252_000
            }),
            destination: ClipDestination::Library,
            snapshot_id: Some("snap-1".into()),
            name: None,
        })]
    );
}

#[gpui_kit::test]
fn a_new_server_value_resets_the_count(cx: &mut TestAppContext) {
    let rig = rig(cx, 1000., CaptureReplayDialog::new);
    let shown = |cx: &mut TestAppContext| rig.with(cx, |dialog, _, cx| dialog.read(cx).status(cx));
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_state(recording(), session(40), cx)
        })
    });
    assert_eq!(shown(cx), BufferStatus::Recording { seconds: Some(40) });
    cx.executor().advance_clock(Duration::from_secs(7));
    cx.run_until_parked();
    assert_eq!(shown(cx), BufferStatus::Recording { seconds: Some(47) });
    // A new value, lower than the line shows: it is the base from then on.
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_state(recording(), session(42), cx)
        })
    });
    assert_eq!(shown(cx), BufferStatus::Recording { seconds: Some(42) });
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(shown(cx), BufferStatus::Recording { seconds: Some(47) });
}

#[gpui_kit::test]
fn a_channel_needs_its_list_and_a_pick(cx: &mut TestAppContext) {
    let rig = rig(cx, 1000., CaptureReplayDialog::new);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_state(recording(), session(60), cx)
        })
    });
    rig.clear();
    rig.click(cx, "capture-target-channel");
    assert_eq!(
        rig.events(),
        [CaptureEvent::NeedDestinations(DestinationKind::Channel)]
    );
    rig.clear();
    rig.click(cx, "capture-go");
    assert!(rig.events().is_empty(), "no channel picked yet");
    rig.with(cx, |dialog, window, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_channels(Some(vec![PickOption::new("c1", "#general")]), window, cx);
            dialog.pick(CaptureTarget::Channel, "c1", window, cx);
        })
    });
    rig.click(cx, "capture-go");
    assert_eq!(
        rig.events(),
        [CaptureEvent::Capture(CaptureRequest {
            minutes: ReplayMinutes::One,
            trim: None,
            destination: ClipDestination::Channel {
                channel_id: "c1".into()
            },
            snapshot_id: None,
            name: None,
        })]
    );
}

#[gpui_kit::test]
fn a_download_takes_the_trim_and_nothing_captures_without_a_buffer(cx: &mut TestAppContext) {
    let rig = rig_sized(cx, 1000., 1400., CaptureReplayDialog::new);
    rig.click(cx, "capture-go");
    assert!(rig.events().is_empty(), "not recording");
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_state(recording(), session(0), cx)
        })
    });
    rig.click(cx, "capture-go");
    assert!(rig.events().is_empty(), "warming up");
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_state(recording(), session(90), cx)
        })
    });
    rig.click(cx, "capture-target-download");
    rig.clear();
    rig.with(cx, |dialog, _, cx| {
        let trim = dialog.read(cx).trim().clone();
        let generation = trim
            .read(cx)
            .pending_snapshot()
            .expect("a snapshot asked for");
        trim.update(cx, |trim, cx| {
            trim.set_snapshot(generation, ready_snapshot("snap-1", 90), cx)
        });
    });
    rig.click(cx, "capture-go");
    assert_eq!(
        rig.events(),
        [CaptureEvent::DownloadOnly {
            minutes: ReplayMinutes::Five,
            // The snapshot holds 90 s; a fresh clip takes its last 30.
            trim: Some(ReplayTrim::seconds(60, 90)),
            snapshot_id: Some("snap-1".into()),
        }]
    );
    rig.clear();
    rig.click(cx, "capture-cancel");
    assert_eq!(rig.events(), [CaptureEvent::Close]);
}

/// The library with players for its clips.
fn library_with_players(
    cx: &mut TestAppContext,
    width: f32,
) -> crate::dms::rig::Rig<ClipLibrary, ClipEvent> {
    use crate::player::fake::{FakeOpener, Script};
    let (opener, _) = FakeOpener::rc(Script::video());
    rig(cx, width, move |window, cx| {
        let players = crate::player::Players::new(
            crate::kit::story_server(),
            opener,
            crate::voice::VideoFrames::for_window(window),
        );
        ClipLibrary::new(true, Some(players), cx)
    })
}

/// A clip playing in a window `width` wide: the player, and whether Full screen is drawn whole
/// inside the clip's card.
fn clip_playing(
    cx: &mut TestAppContext,
    width: f32,
) -> (
    crate::dms::rig::Rig<ClipLibrary, ClipEvent>,
    gpui_kit::Entity<crate::player::VideoPlayer>,
) {
    let rig = library_with_players(cx, width);
    let player = rig.with(cx, |library, _, cx| {
        library.update(cx, |library, cx| {
            library.set_view(ready(vec![clip("a", false)]), cx);
            library.play("a", cx).expect("a video")
        })
    });
    (rig, player)
}

#[gpui_kit::test]
fn a_clip_goes_full_screen_from_its_card_at_any_width(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    // One narrow column, one wide one, and the narrowest cards of a grid.
    for width in [262., 420., 540., 1000.] {
        let (rig, player) = clip_playing(cx, width);
        let (button, card) = rig.with(cx, |_, window, _| {
            (
                window.find("player-expand").bounds(),
                window.find("clip-card-a").bounds(),
            )
        });
        assert!(
            button.right() <= card.right() && button.left() >= card.left(),
            "at {width}: {button:?} is cut off by {card:?}"
        );
        rig.click(cx, "player-expand");
        assert!(
            rig.with(cx, |_, _, cx| player.read(cx).is_expanded()),
            "at {width}"
        );
    }
}

#[gpui_kit::test]
fn a_long_file_name_stays_inside_the_preview(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    for width in [262., 420., 1000.] {
        let rig = library_with_players(cx, width);
        rig.with(cx, |library, _, cx| {
            library.update(cx, |library, cx| {
                let mut long = clip("a", false);
                long.filename = format!("{}.mp4", "ranked finals ".repeat(12));
                library.set_view(ready(vec![long]), cx)
            })
        });
        let (label, card) = rig.with(cx, |_, window, _| {
            (
                window.find("player-caption").bounds(),
                window.find("clip-card-a").bounds(),
            )
        });
        assert!(
            label.right() <= card.right(),
            "at {width}: {label:?} runs out of {card:?}"
        );
    }
}

#[gpui_kit::test]
fn my_library_toggles_shares_and_deletes_after_the_confirm(cx: &mut TestAppContext) {
    let rig = rig(cx, 1000., |_, cx| ClipLibrary::new(true, None, cx));
    rig.with(cx, |library, _, cx| {
        library.update(cx, |library, cx| {
            library.set_view(ready(vec![clip("a", false), clip("b", true)]), cx)
        })
    });
    rig.click(cx, "clip-public-a");
    rig.click(cx, "clip-share-b");
    rig.click(cx, "clip-download-a");
    assert_eq!(
        rig.events(),
        [
            ClipEvent::SetPublic {
                clip_id: "a".into(),
                public: true
            },
            ClipEvent::Share {
                clip_id: "b".into()
            },
            ClipEvent::Download {
                clip_id: "a".into(),
                file_id: "f-a".into(),
                filename: "a.mp4".into()
            },
        ]
    );
    rig.clear();
    rig.click(cx, "clip-delete-a");
    assert!(rig.events().is_empty(), "the confirm first");
    assert!(rig.has(cx, "clip-delete-confirm"));
    rig.click(cx, "clip-delete-confirm");
    assert_eq!(
        rig.events(),
        [ClipEvent::Delete {
            clip_id: "a".into()
        }]
    );
    rig.with(cx, |library, _, cx| {
        library.update(cx, |library, cx| {
            library.set_view(
                ClipsView {
                    busy: vec!["a".into()],
                    ..ready(vec![clip("a", false), clip("b", true)])
                },
                cx,
            )
        })
    });
    assert!(rig.has(cx, "clip-delete-confirm"), "open while it deletes");
    rig.with(cx, |library, _, cx| {
        library.update(cx, |library, cx| {
            library.set_view(ready(vec![clip("b", true)]), cx)
        })
    });
    assert!(!rig.has(cx, "clip-delete-confirm"), "closed once it's gone");
}

#[gpui_kit::test]
fn another_users_clips_only_download_and_a_failure_retries(cx: &mut TestAppContext) {
    let rig = rig(cx, 1000., |_, cx| ClipLibrary::new(false, None, cx));
    rig.with(cx, |library, _, cx| {
        library.update(cx, |library, cx| {
            library.set_view(ready(vec![clip("a", true)]), cx)
        })
    });
    assert!(rig.has(cx, "clip-download-a"));
    assert!(!rig.has(cx, "clip-delete-a"));
    assert!(!rig.has(cx, "clip-share-a"));
    assert!(!rig.has(cx, "clip-public-a"));
    rig.with(cx, |library, _, cx| {
        library.update(cx, |library, cx| {
            library.set_view(
                ClipsView {
                    state: LoadState::Failed {
                        error: ErrorView {
                            code: "x".into(),
                            message: "x".into(),
                            retryable: true,
                            retry_after_ms: None,
                        },
                    },
                    ..ClipsView::default()
                },
                cx,
            )
        })
    });
    rig.click(cx, "clips-retry");
    assert_eq!(rig.events(), [ClipEvent::Retry]);
}

#[gpui_kit::test]
fn share_asks_for_channels_of_the_picked_community_or_dms(cx: &mut TestAppContext) {
    let rig = rig(cx, 1000., |window, cx| {
        ShareClipDialog::new("clip-1", window, cx)
    });
    rig.click(cx, "share-go");
    assert!(rig.events().is_empty(), "no channel picked");
    rig.with(cx, |dialog, window, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_communities(Some(vec![PickOption::new("k1", "Game Night")]), window, cx);
            dialog.pick_community("k1", window, cx);
            dialog.set_channels(
                "k-other",
                Some(vec![PickOption::new("x", "#x")]),
                window,
                cx,
            );
            dialog.set_channels(
                "k1",
                Some(vec![PickOption::new("c1", "#general")]),
                window,
                cx,
            );
            dialog.pick(DestinationKind::Channel, "c1", window, cx);
        })
    });
    rig.click(cx, "share-go");
    assert_eq!(
        rig.events(),
        [ShareEvent::Share {
            clip_id: "clip-1".into(),
            destination: ClipDestination::Channel {
                channel_id: "c1".into()
            },
        }]
    );
    rig.clear();
    rig.click(cx, "share-kind-dm");
    assert_eq!(rig.events(), [ShareEvent::NeedDms]);
    rig.clear();
    rig.click(cx, "share-cancel");
    assert_eq!(rig.events(), [ShareEvent::Close]);
}

// ---- The trim preview. ----

mod preview {
    use super::*;
    use crate::player::Players;
    use crate::player::fake::{Call, FakeOpener, Script};
    use crate::voice::VideoFrames;
    use gpui_kit::test::TestWindowExt as _;
    use semaphore_core::player::{PlaybackState, PlayerEvent};
    use std::time::Duration;

    const S: Duration = Duration::from_secs(1);

    type TrimRig = crate::dms::rig::Rig<TrimTimeline, TrimEvent>;

    /// A shown timeline over 100 s of buffer (the selection 40..100), with players when `fake`.
    fn timeline(cx: &mut TestAppContext, fake: Option<&FakeOpener>) -> TrimRig {
        let rig = rig(cx, 1000., |_, cx| TrimTimeline::new(cx));
        let opener = fake.cloned();
        rig.with(cx, move |trim, window, cx| {
            let players = opener.map(|opener| {
                Players::new(
                    crate::kit::story_server(),
                    std::rc::Rc::new(opener),
                    VideoFrames::for_window(window),
                )
            });
            trim.update(cx, |trim, cx| {
                trim.set_players(players, cx);
                trim.set_session(session(100), cx);
                trim.set_session_id(Some("s".into()), cx);
                trim.set_shown(true, cx);
                let generation = trim.pending_snapshot().expect("a snapshot requested");
                trim.set_snapshot(generation, snapshot("s", 100), cx);
            })
        });
        // The engine says Paused once it has opened without a play; the fake leaves that to us.
        if let Some(fake) = fake {
            rig.with(cx, |_, _, _| {
                fake.handle()
                    .emit(PlayerEvent::State(PlaybackState::Paused))
            });
        }
        rig.clear();
        rig
    }

    fn opened_at_start() -> FakeOpener {
        FakeOpener::new(Script::video().at(40 * S, PlaybackState::Playing))
    }

    #[gpui_kit::test]
    fn the_preview_spins_until_the_first_frame_and_over_a_slow_seek(cx: &mut TestAppContext) {
        let spins = |rig: &TrimRig, cx: &mut TestAppContext| rig.has(cx, "trim-preview-loading");
        let fake = FakeOpener::new(Script::video().no_frame());
        let rig = timeline(cx, Some(&fake));
        assert!(spins(&rig, cx), "open, no frame yet");
        fake.handle().frame([1, 2, 3]);
        fake.handle().emit(PlayerEvent::Seeking(false));
        cx.run_until_parked();
        assert!(!spins(&rig, cx));

        fake.handle().emit(PlayerEvent::Seeking(true));
        cx.run_until_parked();
        assert!(!spins(&rig, cx), "not at once over an old frame");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(150));
        cx.run_until_parked();
        assert!(spins(&rig, cx));
        fake.handle().emit(PlayerEvent::Seeking(false));
        cx.run_until_parked();
        assert!(!spins(&rig, cx));
    }

    #[gpui_kit::test]
    fn the_box_waits_for_the_server_and_only_a_recording_too_short_says_so(
        cx: &mut TestAppContext,
    ) {
        let rig = rig(cx, 1000., |_, cx| TrimTimeline::new(cx));
        let set = |rig: &TrimRig, cx: &mut TestAppContext, view: ReplaySessionView| {
            rig.with(cx, move |trim, _, cx| {
                trim.update(cx, |trim, cx| {
                    trim.set_session(view, cx);
                    trim.set_session_id(Some("s".into()), cx);
                    trim.set_shown(true, cx);
                })
            })
        };
        set(&rig, cx, ReplaySessionView::default());
        assert!(rig.has(cx, "trim-loading"), "the session is being read");
        // Nothing recorded: no snapshot to ask for yet.
        set(&rig, cx, session(0));
        assert!(!rig.has(cx, "trim-loading"));
        assert!(!rig.has(cx, "trim-loading-status"));
        assert_eq!(asks(&rig.events()), 0);
        set(&rig, cx, session(2));
        assert!(rig.has(cx, "trim-loading"));
        assert_eq!(asks(&rig.events()), 1);
    }

    #[gpui_kit::test]
    fn the_wait_is_announced_once_and_says_after_ten_seconds_that_it_is_long(
        cx: &mut TestAppContext,
    ) {
        let fake = FakeOpener::new(Script::video().no_frame());
        let rig = timeline(cx, Some(&fake));
        let words = |rig: &TrimRig, cx: &mut TestAppContext| {
            rig.with(cx, |_, window, _| {
                window
                    .try_find("trim-loading-status")
                    .and_then(|found| found.label().map(str::to_owned))
            })
        };
        assert_eq!(words(&rig, cx).as_deref(), Some("Loading preview"));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(9_900));
        cx.run_until_parked();
        assert_eq!(words(&rig, cx).as_deref(), Some("Loading preview"));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        assert_eq!(
            words(&rig, cx).as_deref(),
            Some("Still loading, this is taking longer than usual")
        );
        fake.handle().frame([1, 2, 3]);
        fake.handle().emit(PlayerEvent::Seeking(false));
        cx.run_until_parked();
        assert!(!rig.has(cx, "trim-loading-status"));
        // The next wait starts again.
        fake.handle().emit(PlayerEvent::Seeking(true));
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(150));
        cx.run_until_parked();
        assert_eq!(words(&rig, cx).as_deref(), Some("Loading preview"));
    }

    fn snapshot(
        id: &str,
        seconds: u32,
    ) -> Result<semaphore_core::model::ReplaySnapshotResult, String> {
        Ok(semaphore_core::model::ReplaySnapshotResult::Ready {
            snapshot: semaphore_core::model::ReplaySnapshot {
                snapshot_id: id.into(),
                duration_seconds: seconds,
                start_ms: 0,
            },
        })
    }

    fn busy() -> Result<semaphore_core::model::ReplaySnapshotResult, String> {
        Ok(semaphore_core::model::ReplaySnapshotResult::Busy {
            message: "A replay preview is already being made. Wait for it to finish.".into(),
        })
    }

    /// Answers the snapshot request on its way.
    fn answer(
        trim: &mut TrimTimeline,
        result: Result<semaphore_core::model::ReplaySnapshotResult, String>,
        cx: &mut gpui_kit::Context<TrimTimeline>,
    ) {
        let generation = trim.pending_snapshot().expect("a request on its way");
        trim.set_snapshot(generation, result, cx);
    }

    /// The snapshot requests among `events`.
    fn asks(events: &[TrimEvent]) -> usize {
        events
            .iter()
            .filter(|event| matches!(event, TrimEvent::NeedSnapshot(_)))
            .count()
    }

    /// A shown timeline over a buffer, which has asked for its first snapshot.
    fn snapshot_timeline(cx: &mut TestAppContext, fake: &FakeOpener) -> TrimRig {
        let rig = rig(cx, 1000., |_, cx| TrimTimeline::new(cx));
        let opener = fake.clone();
        rig.with(cx, move |trim, window, cx| {
            let players = Players::new(
                crate::kit::story_server(),
                std::rc::Rc::new(opener),
                VideoFrames::for_window(window),
            );
            trim.update(cx, |trim, cx| {
                trim.set_players(Some(players), cx);
                trim.set_session(session(100), cx);
                trim.set_session_id(Some("s".into()), cx);
                trim.set_shown(true, cx);
            })
        });
        rig
    }

    #[gpui_kit::test]
    fn a_buffer_previews_a_snapshot_and_a_last_length_takes_a_new_one(cx: &mut TestAppContext) {
        let fake = opened_at_start();
        let rig = snapshot_timeline(cx, &fake);
        assert_eq!(asks(&rig.events()), 1, "once");
        assert!(fake.calls().is_empty(), "nothing to play yet");
        assert!(rig.has(cx, "trim-loading"));
        rig.clear();

        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| answer(trim, snapshot("snap-1", 100), cx))
        });
        assert_eq!(
            rig.events(),
            [TrimEvent::Changed(ReplayTrim::seconds(70, 100))]
        );
        assert_eq!(
            fake.calls(),
            [
                Call::Open("replay-snapshot:snap-1".into()),
                Call::Seek(70 * S)
            ],
            "opened at the clip's start"
        );
        assert_eq!(
            rig.with(cx, |trim, _, cx| trim
                .read(cx)
                .snapshot_id()
                .map(str::to_owned)),
            Some("snap-1".into())
        );
        // The session growing changes nothing: only a new snapshot does.
        rig.clear();
        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| trim.set_session(session(130), cx))
        });
        assert!(rig.events().is_empty());

        // A "Last" length on an old snapshot takes a fresh copy of the buffer.
        cx.executor().advance_clock(STALE_AFTER);
        cx.run_until_parked();
        rig.click(cx, "trim-last-60");
        assert_eq!(asks(&rig.events()), 1);
        rig.click(cx, "trim-last-60");
        assert_eq!(asks(&rig.events()), 1, "one at a time");
        fake.clear();
        rig.clear();
        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| {
                trim.set_handle(End::Start, 80., cx);
                answer(trim, snapshot("snap-2", 130), cx)
            })
        });
        assert_eq!(
            rig.events().last(),
            Some(&TrimEvent::Changed(ReplayTrim::seconds(80, 100))),
            "the clip that was set, at the same moments"
        );
        assert!(
            fake.calls()
                .contains(&Call::Open("replay-snapshot:snap-2".into())),
            "{:?}",
            fake.calls()
        );

        // A failed snapshot shows the server's words in the preview; Retry asks for a new one.
        rig.clear();
        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| {
                trim.refresh(cx);
                answer(
                    trim,
                    Err("A replay preview is already being made.".into()),
                    cx,
                )
            })
        });
        assert!(rig.has(cx, "trim-preview-error"));
        rig.clear();
        rig.click(cx, "trim-preview-retry");
        assert_eq!(asks(&rig.events()), 1);
        assert!(!rig.has(cx, "trim-preview-error"));
    }

    #[gpui_kit::test]
    fn a_preview_refused_for_partial_downloads_says_so_and_offers_no_retry(
        cx: &mut TestAppContext,
    ) {
        let fake = FakeOpener::new(Script::failing(
            semaphore_core::player::PlayerError::NoPartialDownloads,
        ));
        let rig = snapshot_timeline(cx, &fake);
        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| answer(trim, snapshot("snap-1", 130), cx))
        });
        let shown = rig.with(cx, |_, window, _| {
            window
                .find("replay-preview-alert")
                .label()
                .map(str::to_owned)
        });
        assert_eq!(
            shown.as_deref(),
            Some("This server doesn't support partial downloads.")
        );
        assert!(!rig.has(cx, "trim-preview-retry"));
    }

    #[gpui_kit::test]
    fn a_first_snapshot_that_fails_says_why_and_retries(cx: &mut TestAppContext) {
        let fake = opened_at_start();
        let rig = snapshot_timeline(cx, &fake);
        rig.clear();
        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| {
                answer(trim, Err("Your replay is still warming up.".into()), cx)
            })
        });
        assert!(rig.has(cx, "trim-snapshot-failed"));
        assert!(rig.events().is_empty());
        rig.click(cx, "trim-snapshot-retry");
        assert_eq!(asks(&rig.events()), 1);
        assert!(rig.has(cx, "trim-loading"));
    }

    #[gpui_kit::test]
    fn a_clip_of_a_snapshot_sends_its_id(cx: &mut TestAppContext) {
        let rig = rig(cx, 1000., CaptureReplayDialog::new);
        rig.with(cx, |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| {
                dialog.set_state(recording(), session(100), cx)
            })
        });
        let [CaptureEvent::NeedSnapshot(generation)] = rig.events()[..] else {
            panic!("{:?}", rig.events());
        };
        rig.clear();
        rig.with(cx, |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| {
                dialog.set_snapshot(generation, snapshot("snap-1", 100), cx)
            })
        });
        rig.clear();
        rig.click(cx, "capture-go");
        assert_eq!(
            rig.events(),
            [CaptureEvent::Capture(CaptureRequest {
                minutes: ReplayMinutes::Five,
                trim: Some(ReplayTrim::seconds(70, 100)),
                destination: ClipDestination::Library,
                snapshot_id: Some("snap-1".into()),
                name: None,
            })]
        );
        // Queued: the dialog says it's being made and waits; Cancel still closes it.
        rig.clear();
        rig.with(cx, |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| dialog.set_processing(true, cx))
        });
        assert!(rig.has(cx, "capture-processing"));
        rig.click(cx, "capture-go");
        assert!(rig.events().is_empty());
        rig.click(cx, "capture-cancel");
        assert_eq!(rig.events(), [CaptureEvent::Close]);
    }

    #[gpui_kit::test]
    fn a_vp8_share_and_a_busy_server_are_said_in_the_dialog(cx: &mut TestAppContext) {
        let rig = rig(cx, 1000., CaptureReplayDialog::new);
        assert!(!rig.has(cx, "replay-capture-vp8"));
        rig.with(cx, |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| {
                dialog.set_screen_replay_note(
                    Some(
                        semaphore_core::model::ShareVp8Reason::NoEncoder
                            .replay_note()
                            .to_owned(),
                    ),
                    cx,
                )
            })
        });
        assert!(rig.has(cx, "replay-capture-vp8"));
        rig.with(cx, |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| dialog.set_screen_replay_note(None, cx))
        });
        assert!(!rig.has(cx, "replay-capture-vp8"));

        assert!(!rig.has(cx, "replay-capture-busy"));
        rig.with(cx, |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| dialog.set_replay_busy(true, cx))
        });
        assert!(rig.has(cx, "replay-capture-busy"));
        rig.with(cx, |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| dialog.set_replay_busy(false, cx))
        });
        assert!(!rig.has(cx, "replay-capture-busy"));
    }

    #[gpui_kit::test]
    fn an_answer_to_an_older_request_is_dropped(cx: &mut TestAppContext) {
        let fake = opened_at_start();
        let rig = snapshot_timeline(cx, &fake);
        let first = rig
            .with(cx, |trim, _, cx| trim.read(cx).pending_snapshot())
            .unwrap();
        // The share restarts while the first is made: a new session, a new request.
        rig.clear();
        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| trim.set_session_id(Some("s2".into()), cx))
        });
        assert_eq!(asks(&rig.events()), 1);
        rig.clear();
        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| {
                trim.set_snapshot(first, snapshot("old-share", 100), cx)
            })
        });
        assert!(
            rig.events().is_empty(),
            "the old share's snapshot is dropped"
        );
        assert_eq!(
            rig.with(cx, |trim, _, cx| trim
                .read(cx)
                .snapshot_id()
                .map(str::to_owned)),
            None
        );
        assert!(fake.calls().is_empty());
        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| answer(trim, snapshot("new-share", 100), cx))
        });
        assert_eq!(
            rig.with(cx, |trim, _, cx| trim
                .read(cx)
                .snapshot_id()
                .map(str::to_owned)),
            Some("new-share".into())
        );
    }

    #[gpui_kit::test]
    fn a_busy_server_is_asked_again_with_the_spinner_then_says_so(cx: &mut TestAppContext) {
        let fake = opened_at_start();
        let rig = snapshot_timeline(cx, &fake);
        rig.clear();
        for wait in BUSY_RETRIES {
            rig.with(cx, |trim, _, cx| {
                trim.update(cx, |trim, cx| answer(trim, busy(), cx))
            });
            assert!(rig.has(cx, "trim-loading"), "the spinner stays");
            assert!(!rig.has(cx, "trim-snapshot-failed"));
            cx.executor().advance_clock(wait - Duration::from_millis(1));
            cx.run_until_parked();
            assert_eq!(asks(&rig.events()), 0, "not before {wait:?}");
            cx.executor().advance_clock(Duration::from_millis(1));
            cx.run_until_parked();
            assert_eq!(asks(&rig.events()), 1, "after {wait:?}");
            rig.clear();
        }
        // The waits ran out: the server's words, and Retry.
        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| answer(trim, busy(), cx))
        });
        assert!(rig.has(cx, "trim-snapshot-failed"));
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
        assert_eq!(asks(&rig.events()), 0);
        // A busy answer then a snapshot: it plays.
        rig.click(cx, "trim-snapshot-retry");
        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| answer(trim, busy(), cx))
        });
        cx.executor().advance_clock(BUSY_RETRIES[0]);
        cx.run_until_parked();
        rig.with(cx, |trim, _, cx| {
            trim.update(cx, |trim, cx| answer(trim, snapshot("snap-1", 100), cx))
        });
        assert!(
            fake.calls()
                .contains(&Call::Open("replay-snapshot:snap-1".into()))
        );
    }

    #[gpui_kit::test]
    fn a_capture_that_finds_its_snapshot_gone_takes_a_fresh_one(cx: &mut TestAppContext) {
        let rig = rig(cx, 1000., CaptureReplayDialog::new);
        rig.with(cx, |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| {
                dialog.set_state(recording(), session(100), cx)
            })
        });
        let answer_dialog = |rig: &crate::dms::rig::Rig<CaptureReplayDialog, CaptureEvent>,
                             cx: &mut TestAppContext,
                             id: &'static str,
                             seconds: u32| {
            rig.with(cx, move |dialog, _, cx| {
                dialog.update(cx, |dialog, cx| {
                    let generation = dialog.trim().read(cx).pending_snapshot().unwrap();
                    dialog.set_snapshot(generation, snapshot(id, seconds), cx)
                })
            })
        };
        answer_dialog(&rig, cx, "snap-1", 100);
        rig.with(cx, |dialog, _, cx| {
            let trim = dialog.read(cx).trim().clone();
            trim.update(cx, |trim, cx| trim.set_handle(End::Start, 70., cx));
        });
        rig.clear();
        rig.click(cx, "capture-go");
        rig.with(cx, |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| {
                dialog.set_busy(true, cx);
                dialog.snapshot_gone(cx);
            })
        });
        let events = rig.events();
        assert!(
            matches!(events.last(), Some(CaptureEvent::NeedSnapshot(_))),
            "{events:?}"
        );
        assert!(rig.has(cx, "capture-notice"));
        // The fresh one keeps the clip that was set, at the same moments.
        answer_dialog(&rig, cx, "snap-2", 160);
        rig.clear();
        rig.click(cx, "capture-go");
        assert_eq!(
            rig.events(),
            [CaptureEvent::Capture(CaptureRequest {
                minutes: ReplayMinutes::Five,
                trim: Some(ReplayTrim::seconds(70, 100)),
                destination: ClipDestination::Library,
                snapshot_id: Some("snap-2".into()),
                name: None,
            })]
        );
        assert!(
            !rig.has(cx, "capture-notice"),
            "said until the next capture"
        );
    }

    #[gpui_kit::test]
    fn a_preview_without_sound_says_so(cx: &mut TestAppContext) {
        let mut script = Script::video().at(40 * S, PlaybackState::Playing);
        if let Some(Ok(meta)) = &mut script.open {
            meta.has_audio = false;
        }
        let fake = FakeOpener::new(script);
        let rig = timeline(cx, Some(&fake));
        assert!(rig.has(cx, "trim-preview-video-only"));
        let rig = timeline(cx, Some(&opened_at_start()));
        assert!(!rig.has(cx, "trim-preview-video-only"));
    }
}

#[gpui_kit::test]
fn capture_sends_the_typed_name_and_offers_the_profile_once_saved(cx: &mut TestAppContext) {
    let rig = rig(cx, 1000., CaptureReplayDialog::new);
    rig.with(cx, |dialog, window, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_state(recording(), session(252), cx);
            dialog.type_name("  Last corner ", window, cx);
        })
    });
    rig.clear();
    rig.click(cx, "capture-go");
    assert!(matches!(
        rig.events().as_slice(),
        [CaptureEvent::Capture(request)] if request.name.as_deref() == Some("Last corner")
    ));
    rig.clear();
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| dialog.set_saved("c9".into(), cx))
    });
    rig.click(cx, "capture-public");
    assert_eq!(
        rig.events(),
        [CaptureEvent::SetPublic {
            clip_id: "c9".into(),
            public: true
        }]
    );
    rig.clear();
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| dialog.set_public_result(true, None, cx))
    });
    rig.click(cx, "capture-done");
    assert_eq!(rig.events(), [CaptureEvent::Close]);
}

#[gpui_kit::test]
fn renaming_a_clip_takes_the_default_when_left_empty(cx: &mut TestAppContext) {
    let rig = library_with_players(cx, 1000.);
    rig.with(cx, |library, window, cx| {
        library.update(cx, |library, cx| {
            library.set_time(TimeFormat::fixed(0), cx);
            library.set_view(ready(vec![clip("a", false)]), cx);
            library.ask_rename("a", window, cx);
            library.confirm_rename(cx);
        })
    });
    assert_eq!(
        rig.events(),
        [ClipEvent::Rename {
            clip_id: "a".into(),
            name: model::default_name(&TimeFormat::fixed(0), 0),
        }]
    );
}

/// The capture dialog with players, showing its first snapshot, the last two minutes chosen.
fn previewing_two_minutes(
    cx: &mut TestAppContext,
) -> (
    crate::dms::rig::Rig<CaptureReplayDialog, CaptureEvent>,
    crate::player::fake::FakeOpener,
) {
    use crate::player::fake::{FakeOpener, Script};
    let fake = FakeOpener::new(Script::video());
    let opener = fake.clone();
    let rig = rig(cx, 1000., CaptureReplayDialog::new);
    rig.with(cx, move |dialog, window, cx| {
        let players = crate::player::Players::new(
            crate::kit::story_server(),
            std::rc::Rc::new(opener),
            crate::voice::VideoFrames::for_window(window),
        );
        dialog.update(cx, |dialog, cx| {
            dialog.set_players(Some(players), cx);
            dialog.set_state(recording(), session(252), cx);
            dialog.set_preset(2, cx);
        })
    });
    answer_preview(&rig, cx, "snap-1");
    (rig, fake)
}

fn answer_preview(
    rig: &crate::dms::rig::Rig<CaptureReplayDialog, CaptureEvent>,
    cx: &mut TestAppContext,
    id: &'static str,
) {
    rig.with(cx, |dialog, _, cx| {
        let trim = dialog.read(cx).trim().clone();
        let generation = trim
            .read(cx)
            .pending_snapshot()
            .expect("a snapshot asked for");
        trim.update(cx, |trim, cx| {
            trim.set_snapshot(generation, ready_snapshot(id, 252), cx)
        });
    });
}

#[gpui_kit::test]
fn a_saved_clip_closes_the_trim_preview(cx: &mut TestAppContext) {
    let (rig, fake) = previewing_two_minutes(cx);
    assert_eq!(fake.alive(), 1);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| dialog.set_saved("c9".into(), cx))
    });
    assert_eq!(fake.alive(), 0);
}

#[gpui_kit::test]
fn a_refused_rename_keeps_the_dialog_and_says_why(cx: &mut TestAppContext) {
    let rig = library_with_players(cx, 1000.);
    rig.with(cx, |library, window, cx| {
        library.update(cx, |library, cx| {
            library.set_view(ready(vec![clip("a", false)]), cx);
            library.ask_rename("a", window, cx);
            library.confirm_rename(cx);
            let mut view = ready(vec![clip("a", false)]);
            view.busy = vec!["a".into()];
            library.set_view(view, cx);
            let mut view = ready(vec![clip("a", false)]);
            view.error = Some(semaphore_core::model::ErrorView {
                code: "BAD_REQUEST".into(),
                message: "Not that name".into(),
                retryable: false,
                retry_after_ms: None,
            });
            library.set_view(view, cx);
        })
    });
    assert!(rig.has(cx, "clip-rename-save"));
    rig.clear();
    rig.click(cx, "clip-rename-save");
    assert!(matches!(
        rig.events().as_slice(),
        [ClipEvent::Rename { .. }]
    ));
}

#[gpui_kit::test]
fn a_clips_player_is_labelled_with_its_name(cx: &mut TestAppContext) {
    let rig = library_with_players(cx, 1000.);
    let named = |name: &str| {
        let mut clip = clip("a", false);
        clip.name = Some(name.into());
        clip
    };
    let first = named("Boss fight");
    // Renamed after it was posted: the file name stays.
    let second = named("The comeback");
    let labels = rig.with(cx, |library, _, cx| {
        [first, second].map(|clip| {
            library.update(cx, |library, cx| {
                library.set_view(ready(vec![clip]), cx);
                let video = library.play("a", cx).expect("a video");
                video.read(cx).source().filename.clone()
            })
        })
    });
    assert_eq!(labels, ["Boss fight", "The comeback"]);
}

#[gpui_kit::test]
fn a_local_replay_for_an_old_server_is_downloaded_only_also_after_the_share(
    cx: &mut TestAppContext,
) {
    let rig = rig_sized(cx, 1000., 1400., CaptureReplayDialog::new);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_local(cx);
            dialog.set_clip_server(false, cx);
            dialog.set_local_buffer("local-a".into(), 83, false, cx);
            // No preview here: a whole number of minutes needs none.
            dialog.set_preset(5, cx);
        })
    });
    assert!(rig.has(cx, "capture-download-only"));
    // The other choices are there and do nothing.
    rig.clear();
    rig.click(cx, "capture-target-library");
    rig.click(cx, "capture-go");
    assert_eq!(
        rig.events(),
        [CaptureEvent::DownloadOnly {
            minutes: DEFAULT_PRESET,
            trim: None,
            snapshot_id: None,
        }]
    );
    rig.clear();
    // The share ends: the line says so, the count holds and it can still be saved.
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_local_buffer("local-a".into(), 83, true, cx);
            assert_eq!(dialog.status(cx), BufferStatus::Stopped { seconds: 83 });
        })
    });
    assert_eq!(
        BufferStatus::Stopped { seconds: 83 }.line(),
        "Sharing stopped. 1:23 kept."
    );
    rig.click(cx, "capture-go");
    assert_eq!(rig.events().len(), 1);
}

#[gpui_kit::test]
fn a_phone_shows_the_low_disk_line_without_scrolling(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let rig = crate::dms::rig::rig_sized(cx, 390., 844., CaptureReplayDialog::new);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_local(cx);
            dialog.set_local_buffer("local-1".into(), 64, false, cx);
            dialog.set_screen_replay_note(
                Some(semaphore_core::model::LOCAL_REPLAY_LOW_DISK.into()),
                cx,
            );
        })
    });
    let (line, body) = rig.with(cx, |_, window, _| {
        assert!(
            window.try_find("capture-screen-note").is_none(),
            "said once"
        );
        (
            window.find("capture-low-disk").bounds(),
            window.find("capture-body").bounds(),
        )
    });
    assert!(
        line.top() >= body.top() && line.bottom() <= body.bottom(),
        "{line:?} in {body:?}"
    );
    // A save that found no room says it in the same place.
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_screen_replay_note(None, cx);
            dialog.set_failed(
                Some(semaphore_core::model::LOCAL_REPLAY_LOW_DISK.into()),
                cx,
            );
        })
    });
    assert!(rig.has(cx, "capture-low-disk"));
}

#[gpui_kit::test]
fn a_clip_on_its_way_is_cancelled_retried_or_left(cx: &mut TestAppContext) {
    let rig = rig_sized(cx, 1000., 1400., CaptureReplayDialog::new);
    let upload = |failed: bool| semaphore_core::model::ClipUploadView {
        id: 7,
        title: "Ace".into(),
        size_bytes: 100,
        sent_bytes: 40,
        saving: false,
        maybe_saved: false,
        destination_refused: failed,
        failed: failed.then(|| semaphore_core::model::ErrorView {
            code: "FAILED".into(),
            message: "broke".into(),
            retryable: true,
            retry_after_ms: None,
        }),
    };
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_local(cx);
            dialog.set_local_buffer("local-a".into(), 83, false, cx);
            dialog.set_upload(Some(upload(false)), cx);
            dialog.set_preset(5, cx);
        })
    });
    rig.clear();
    assert!(rig.has(cx, "capture-cancel-upload"));
    use gpui_kit::test::TestWindowExt as _;
    let retry = || {
        gpui::ElementId::NamedChild(
            std::sync::Arc::new(gpui::ElementId::from("capture-upload")),
            "retry".into(),
        )
    };
    assert!(!rig.with(cx, |_, window, _| window.try_find(retry()).is_some()));
    // Nothing else is captured meanwhile.
    rig.click(cx, "capture-go");
    assert_eq!(rig.events(), []);
    rig.click(cx, "capture-cancel");
    rig.click(cx, "capture-cancel-upload");
    assert_eq!(
        rig.events(),
        [CaptureEvent::Close, CaptureEvent::CancelUpload(7)]
    );
    rig.clear();
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| dialog.set_upload(Some(upload(true)), cx))
    });
    rig.with(cx, |_, window, cx| window.click(retry(), cx));
    cx.run_until_parked();
    assert_eq!(rig.events(), [CaptureEvent::RetryUpload(7)]);
    rig.clear();
    // Stopped: the file can be taken elsewhere or discarded, and another clip captured.
    rig.click(cx, "capture-download-instead");
    rig.click(cx, "capture-upload-library");
    rig.click(cx, "capture-cancel-upload");
    assert_eq!(
        rig.events(),
        [
            CaptureEvent::DownloadUpload(7),
            CaptureEvent::UploadToLibrary(7),
            CaptureEvent::CancelUpload(7),
        ]
    );
    rig.clear();
    rig.click(cx, "capture-go");
    assert!(matches!(rig.events()[..], [CaptureEvent::Capture(_)]));
    // While the server saves it, it can't be cancelled.
    let mut saving = upload(false);
    saving.saving = true;
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| dialog.set_upload(Some(saving), cx))
    });
    assert!(!rig.has(cx, "capture-cancel-upload"));
    assert!(rig.has(cx, "capture-cancel"));
}

#[gpui_kit::test]
fn a_preset_stays_picked_whatever_the_length_becomes(cx: &mut TestAppContext) {
    let rig = rig_sized(cx, 1000., 1400., CaptureReplayDialog::new);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_local(cx);
            dialog.set_local_length(15, None, cx);
            dialog.set_preset(15, cx);
            for (length, picked) in [(20, 10), (5, 5), (20, 5)] {
                dialog.set_local_length(length, None, cx);
                assert_eq!(dialog.minutes(), picked, "length {length}");
            }
        })
    });
}

#[gpui_kit::test]
fn a_clip_that_will_be_too_large_for_the_server_is_said_before_it_is_made(cx: &mut TestAppContext) {
    const LINE: &str = "capture-may-be-too-large";
    let rig = rig_sized(cx, 1000., 1400., CaptureReplayDialog::new);
    let set = |cx: &mut TestAppContext, held: u32, preset: u32, limit: Option<u64>| {
        rig.with(cx, |dialog, _, cx| {
            dialog.update(cx, |dialog, cx| {
                dialog.set_local(cx);
                dialog.set_local_length(20, Some(9_128_000), cx);
                dialog.set_local_limit(limit, cx);
                dialog.set_local_buffer("local-a".into(), held, false, cx);
                dialog.set_preset(preset, cx);
            })
        });
    };
    let gigabyte = Some(1024 * 1024 * 1024);
    // Five minutes is over this limit; the 30 s a fresh dialog would take is not.
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| {
            dialog.set_local(cx);
            dialog.set_local_length(20, Some(9_128_000), cx);
            dialog.set_local_limit(Some(100 * 1024 * 1024), cx);
            dialog.set_local_buffer("local-a".into(), 1200, false, cx);
        })
    });
    assert!(!rig.has(cx, LINE));
    set(cx, 1200, 20, gigabyte);
    assert!(rig.has(cx, LINE));
    rig.clear();
    // It doesn't stop the capture.
    rig.click(cx, "capture-go");
    assert_eq!(rig.events().len(), 1);
    // A shorter preset, little recorded, and a server that hasn't said its limit.
    for (held, preset, limit) in [(1200, 10, gigabyte), (200, 20, gigabyte), (1200, 20, None)] {
        set(cx, held, preset, limit);
        assert!(!rig.has(cx, LINE), "{held} {preset} {limit:?}");
    }
    // Only downloaded: there is no limit to be over.
    set(cx, 1200, 20, gigabyte);
    rig.with(cx, |dialog, _, cx| {
        dialog.update(cx, |dialog, cx| dialog.set_clip_server(false, cx))
    });
    assert!(!rig.has(cx, LINE));
}

#[test]
fn a_local_buffer_goes_to_its_length_and_the_servers_stays_at_ten_minutes() {
    let recording = ReplayState::Recording {
        session_id: "s".into(),
    };
    // The server's buffer stays at ten minutes; a local one goes to its length.
    assert_eq!(
        buffer_status(&recording, &session(1500), Duration::ZERO),
        BufferStatus::Recording { seconds: Some(600) }
    );
    assert_eq!(
        model::buffer_status_up_to(&recording, &session(1500), Duration::ZERO, 1200),
        BufferStatus::Recording {
            seconds: Some(1200)
        }
    );
}
