//! Settings that can't be saved are said on screen: once at the start for a file this build
//! leaves alone, and after a failed retry for a write that fails.

use super::AppRoot;
use super::inbox::tests::{AppRig, RecordingNotifier, app_rig, test_config};
use crate::settings::{SETTINGS_FILE, SettingsStore};
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "semaphore-settings-notice-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// Every write fails from here: a file where the settings' directory was.
    fn break_writes(&self) {
        std::fs::remove_dir_all(&self.0).unwrap();
        std::fs::write(&self.0, "in the way").unwrap();
    }

    fn mend_writes(&self) {
        std::fs::remove_file(&self.0).unwrap();
        std::fs::create_dir_all(&self.0).unwrap();
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_file(&self.0);
    }
}

fn has(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
    let id = id.to_owned();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .expect("window")
}

fn change(cx: &mut TestAppContext, root: &Entity<AppRoot>, percent: u8) {
    root.update(cx, |root, cx| {
        root.update_settings(cx, |settings| settings.voice.soundboard_volume = percent);
    });
}

fn delayed_save_runs(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
}

/// A rig whose root keeps its settings in `dir`, with no notice yet.
fn saving(cx: &mut TestAppContext, dir: &Dir) -> AppRig {
    let rig = app_rig(cx, false);
    rig.root
        .update(cx, |root, _| root.settings = SettingsStore::load(&dir.0));
    rig
}

#[gpui_kit::test]
fn a_failed_save_is_retried_and_nothing_is_said_when_the_retry_works(cx: &mut TestAppContext) {
    let dir = Dir::new();
    let rig = saving(cx, &dir);
    dir.break_writes();
    change(cx, &rig.root, 20);
    assert!(!has(cx, rig.window, "settings-notice"));
    dir.mend_writes();
    delayed_save_runs(cx);
    assert_eq!(
        SettingsStore::load(&dir.0).get().voice.soundboard_volume,
        20
    );
    assert!(!has(cx, rig.window, "settings-notice"));
}

#[gpui_kit::test]
fn a_save_that_fails_twice_is_said_until_dismissed_or_a_save_works(cx: &mut TestAppContext) {
    let dir = Dir::new();
    let rig = saving(cx, &dir);
    dir.break_writes();
    change(cx, &rig.root, 20);
    delayed_save_runs(cx);
    assert!(has(cx, rig.window, "settings-notice"));

    // A save that works takes it away, and the next run of failures is said again.
    dir.mend_writes();
    change(cx, &rig.root, 30);
    assert!(!has(cx, rig.window, "settings-notice"));
    dir.break_writes();
    change(cx, &rig.root, 40);
    delayed_save_runs(cx);
    assert!(has(cx, rig.window, "settings-notice"));

    // Dismissed, it stays away while the writes go on failing.
    cx.update_window(rig.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("settings-alert-dismiss", cx);
    })
    .expect("window");
    assert!(!has(cx, rig.window, "settings-notice"));
    change(cx, &rig.root, 50);
    delayed_save_runs(cx);
    assert!(!has(cx, rig.window, "settings-notice"));
}

#[gpui_kit::test]
fn quitting_after_a_save_that_failed_tries_once_more(cx: &mut TestAppContext) {
    let dir = Dir::new();
    let rig = saving(cx, &dir);
    dir.break_writes();
    change(cx, &rig.root, 20);
    delayed_save_runs(cx);
    assert!(has(cx, rig.window, "settings-notice"));
    dir.mend_writes();
    rig.root.update(cx, |root, _| root.flush_pending_settings());
    assert_eq!(
        SettingsStore::load(&dir.0).get().voice.soundboard_volume,
        20
    );
}

#[gpui_kit::test]
fn a_newer_versions_file_is_said_at_start_and_left_alone(cx: &mut TestAppContext) {
    let dir = Dir::new();
    let newer = r#"{"version":999,"mystery":true}"#;
    std::fs::write(dir.0.join(SETTINGS_FILE), newer).unwrap();
    // The whole app starts, its runtime thread included.
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        semaphore_ui::theme::init(cx);
        semaphore_ui::messages::init(cx);
    });
    let mut config = test_config(Arc::new(RecordingNotifier::default()));
    config.data_dir = dir.0.clone();
    config.settings = SettingsStore::load(&dir.0);
    let (window, root) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |window, cx| {
            cx.new(|cx| AppRoot::new(config, window, cx))
        })
        .expect("window")
    });
    assert!(has(cx, window, "settings-notice"));

    change(cx, &root, 20);
    delayed_save_runs(cx);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("settings-alert-dismiss", cx);
    })
    .expect("window");
    assert!(!has(cx, window, "settings-notice"));
    change(cx, &root, 30);
    delayed_save_runs(cx);
    assert!(!has(cx, window, "settings-notice"), "once per run");
    assert_eq!(
        std::fs::read_to_string(dir.0.join(SETTINGS_FILE)).unwrap(),
        newer
    );
}
