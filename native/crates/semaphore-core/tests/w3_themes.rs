//! Named themes and custom looks through `Core::appearance` and `Core::update_appearance`.

mod common;

use common::Rig;
use common::w3::appearance_json;
use semaphore_core::backend::BackendError;
use semaphore_core::model::{
    AccentColor, AppearancePatch, CustomLook, CustomPick, Rgb, ThemeIntensity, ThemeLook,
    ThemeMode, ThemePick,
};
use semaphore_wire::enums::ErrorCode;
use serde_json::{Value, json};

/// A server with themes: `customBaseColor` is in its answer.
fn themed(dark: Option<&str>, light: Option<&str>) -> Value {
    let mut row = appearance_json("dark", "purple", "minimal");
    row["darkTheme"] = json!(dark);
    row["lightTheme"] = json!(light);
    row["customDark"] = Value::Null;
    row["customLight"] = Value::Null;
    row["customBaseColor"] = json!("#112233");
    row["customIntensity"] = json!("balanced");
    row
}

fn rgb(hex: &str) -> Rgb {
    Rgb::parse(hex).unwrap()
}

fn look(base: &str, accent: &str) -> CustomLook {
    CustomLook {
        base: rgb(base),
        accent: rgb(accent),
        tint_hundredths: 260,
        shade: "rich".into(),
    }
}

async fn rig(row: Value) -> Rig {
    let rig = Rig::new();
    rig.backend.w3.answer("appearance", row.clone());
    rig.backend.w3.answer("update_appearance", row);
    rig.signed_in().await
}

fn sent(rig: &Rig) -> Value {
    let call = rig
        .backend
        .w3
        .calls()
        .into_iter()
        .rev()
        .find(|call| call.starts_with("update_appearance "))
        .expect("a PATCH was sent");
    serde_json::from_str(call.trim_start_matches("update_appearance ")).unwrap()
}

async fn send(rig: &Rig, patch: AppearancePatch) -> Value {
    rig.core.update_appearance(patch).await.unwrap();
    sent(rig)
}

#[tokio::test]
async fn the_picks_and_custom_looks_are_read() {
    let mut row = themed(Some("midnight"), None);
    row["customLight"] =
        json!({ "base": "#abcdef", "accent": "#010203", "tint": 2.6, "shade": "rich" });
    let rig = rig(row).await;
    let shown = rig.core.appearance().appearance;
    let own = shown.themes.clone().expect("the server has themes");
    assert_eq!(own.dark.as_deref(), Some("midnight"));
    assert_eq!(own.light, None);
    assert_eq!(own.custom_base, rgb("#112233"));
    assert_eq!(own.custom_intensity, ThemeIntensity::Balanced);
    assert_eq!(own.custom_light, Some(look("#abcdef", "#010203")));
    assert_eq!(
        shown.look(ThemeMode::Dark),
        ThemeLook::Theme {
            id: "midnight".into()
        }
    );
    assert_eq!(
        shown.look(ThemeMode::Light),
        ThemeLook::Custom {
            look: look("#abcdef", "#010203")
        }
    );
}

#[tokio::test]
async fn a_server_without_themes_is_never_sent_their_fields() {
    let rig = rig(appearance_json("dark", "purple", "minimal")).await;
    assert_eq!(rig.core.appearance().appearance.themes, None);
    let body = send(
        &rig,
        AppearancePatch {
            mode: Some(ThemeMode::Light),
            dark_theme: Some(ThemePick::Named { id: "taxi".into() }),
            custom_light: Some(CustomPick::Reset),
            ..AppearancePatch::default()
        },
    )
    .await;
    assert_eq!(body, json!({ "themeMode": "light" }));
}

#[tokio::test]
async fn a_theme_pick_sends_its_id_and_custom_sends_null() {
    let rig = rig(themed(None, None)).await;
    let body = send(
        &rig,
        AppearancePatch {
            mode: Some(ThemeMode::Light),
            light_theme: Some(ThemePick::Named { id: "taxi".into() }),
            ..AppearancePatch::default()
        },
    )
    .await;
    assert_eq!(body, json!({ "themeMode": "light", "lightTheme": "taxi" }));
    let body = send(
        &rig,
        AppearancePatch {
            dark_theme: Some(ThemePick::Custom),
            ..AppearancePatch::default()
        },
    )
    .await;
    assert_eq!(body, json!({ "darkTheme": null }));
}

#[tokio::test]
async fn a_custom_edit_and_a_reset_also_pick_custom_for_their_mode() {
    let rig = rig(themed(Some("midnight"), Some("taxi"))).await;
    let body = send(
        &rig,
        AppearancePatch {
            custom_dark: Some(CustomPick::Look {
                look: look("#000000", "#ffffff"),
            }),
            ..AppearancePatch::default()
        },
    )
    .await;
    assert_eq!(
        body,
        json!({
            "darkTheme": null,
            "customDark": { "base": "#000000", "accent": "#ffffff", "tint": 2.6, "shade": "rich" },
        })
    );
    let body = send(
        &rig,
        AppearancePatch {
            custom_light: Some(CustomPick::Reset),
            ..AppearancePatch::default()
        },
    )
    .await;
    assert_eq!(body, json!({ "lightTheme": null, "customLight": null }));
}

/// An app that doesn't pick themes yet sends a color: it is the person's own, in both modes (the
/// intensity filled from what is served), and
/// the body still names a theme field, so the server doesn't take this for an older app.
#[tokio::test]
async fn a_lone_color_becomes_the_custom_color_of_both_modes() {
    let rig = rig(themed(Some("midnight"), None)).await;
    let body = send(
        &rig,
        AppearancePatch {
            base: Some(rgb("#aa0000")),
            ..AppearancePatch::default()
        },
    )
    .await;
    assert_eq!(
        body,
        json!({
            "customBaseColor": "#aa0000", "customIntensity": "minimal",
            "darkTheme": null, "lightTheme": null, "customDark": null, "customLight": null,
        })
    );
}

/// What is shown, sent back with a mode change, ends no theme.
#[tokio::test]
async fn an_echo_of_what_is_shown_is_left_out() {
    let mut row = themed(Some("midnight"), None);
    row["baseColor"] = json!("#1d4ed8");
    row["intensity"] = json!("vibrant");
    let rig = rig(row).await;
    let body = send(
        &rig,
        AppearancePatch {
            mode: Some(ThemeMode::Light),
            base: Some(rgb("#1d4ed8")),
            intensity: Some(ThemeIntensity::Vibrant),
            accent: Some(AccentColor::Purple),
            ..AppearancePatch::default()
        },
    )
    .await;
    assert_eq!(body, json!({ "themeMode": "light" }));
}

#[tokio::test]
async fn a_pick_shows_at_once_with_the_older_color_and_goes_back_when_refused() {
    let rig = rig(themed(None, None)).await;
    let before = rig.core.appearance().appearance;
    let hold = rig.backend.w3.hold("update_appearance");
    let pick = rig.core.update_appearance(AppearancePatch {
        dark_theme: Some(ThemePick::Named {
            id: "midnight".into(),
        }),
        ..AppearancePatch::default()
    });
    let (result, ()) = tokio::join!(pick, async {
        tokio::task::yield_now().await;
        let shown = rig.core.appearance().appearance;
        assert_eq!(
            shown.look(ThemeMode::Dark),
            ThemeLook::Theme {
                id: "midnight".into()
            }
        );
        assert_eq!(shown.base, rgb("#1d4ed8"));
        assert_eq!(shown.intensity, ThemeIntensity::Vibrant);
        rig.backend.w3.fail_next(
            "update_appearance",
            BackendError {
                status: 400,
                code: ErrorCode::Unknown("VALIDATION".into()),
                message: "no".into(),
                retryable: false,
                retry_after_ms: None,
            },
        );
        hold.send(()).unwrap();
    });
    assert!(result.is_err());
    // The pick stays on screen, not saved.
    let shown = rig.core.appearance().appearance;
    assert_ne!(shown, before);
    assert_eq!(
        shown_theme(&rig, ThemeMode::Dark).as_deref(),
        Some("midnight")
    );
    assert!(rig.core.appearance().save_failed);

    // "Try again" sends the same change.
    rig.backend
        .w3
        .answer("update_appearance", themed(Some("midnight"), None));
    rig.core.retry_appearance_save().await.unwrap();
    assert_eq!(sent(&rig), json!({ "darkTheme": "midnight" }));
    assert!(!rig.core.appearance().save_failed);
    let count = rig.backend.w3.count("update_appearance");
    rig.core.retry_appearance_save().await.unwrap();
    assert_eq!(rig.backend.w3.count("update_appearance"), count);
}

#[tokio::test]
async fn an_unknown_theme_draws_the_served_color_in_its_own_mode_only() {
    let mut row = themed(Some("from-the-future"), Some("also-new"));
    row["baseColor"] = json!("#654321");
    let rig = rig(row).await;
    let shown = rig.core.appearance().appearance;
    assert_eq!(
        shown.look(ThemeMode::Dark),
        ThemeLook::Color {
            base: rgb("#654321"),
            intensity: ThemeIntensity::Minimal
        }
    );
    assert_eq!(
        shown.look(ThemeMode::Light),
        ThemeLook::Color {
            base: rgb("#112233"),
            intensity: ThemeIntensity::Balanced
        }
    );
}

#[tokio::test]
async fn signing_out_drops_the_picks() {
    let rig = rig(themed(Some("midnight"), Some("taxi"))).await;
    assert!(rig.core.appearance().appearance.themes.is_some());
    rig.core.sign_out().await.unwrap();
    assert_eq!(rig.core.appearance().appearance.themes, None);
}

fn refused() -> BackendError {
    BackendError {
        status: 500,
        code: ErrorCode::Unknown("X".into()),
        message: "no".into(),
        retryable: false,
        retry_after_ms: None,
    }
}

fn dark(id: &str) -> AppearancePatch {
    AppearancePatch {
        dark_theme: Some(ThemePick::Named { id: id.into() }),
        ..AppearancePatch::default()
    }
}

fn light(id: &str) -> AppearancePatch {
    AppearancePatch {
        light_theme: Some(ThemePick::Named { id: id.into() }),
        ..AppearancePatch::default()
    }
}

fn shown_theme(rig: &Rig, mode: ThemeMode) -> Option<String> {
    let themes = rig.core.appearance().appearance.themes.expect("themes");
    themes.pick(mode).map(str::to_owned)
}

fn saves(rig: &Rig) -> usize {
    rig.backend.w3.count("update_appearance")
}

async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

/// A test that waits fails, and does not hang, when the code under it is broken.
async fn limited(test: impl std::future::Future<Output = ()>) {
    tokio::time::timeout(std::time::Duration::from_secs(20), test)
        .await
        .expect("the test finishes");
}

type Sending = tokio::task::JoinHandle<Result<(), semaphore_core::CoreError>>;

/// Sends `patch` and runs until it waits for the server.
async fn start(rig: &Rig, patch: AppearancePatch) -> Sending {
    let core = rig.core.clone();
    let task = tokio::spawn(async move { core.update_appearance(patch).await });
    settle().await;
    task
}

#[tokio::test]
async fn a_refused_pick_is_sent_again_with_the_next_one() {
    limited(async {
        let rig = rig(themed(None, None)).await;
        rig.backend.w3.fail_next("update_appearance", refused());
        assert!(rig.core.update_appearance(dark("midnight")).await.is_err());
        assert!(rig.core.appearance().save_failed);
        assert_eq!(
            shown_theme(&rig, ThemeMode::Dark).as_deref(),
            Some("midnight")
        );

        rig.backend
            .w3
            .answer("update_appearance", themed(Some("midnight"), Some("taxi")));
        rig.core.update_appearance(light("taxi")).await.unwrap();
        assert_eq!(
            sent(&rig),
            json!({ "darkTheme": "midnight", "lightTheme": "taxi" })
        );
        assert!(!rig.core.appearance().save_failed);
        assert_eq!(
            shown_theme(&rig, ThemeMode::Dark).as_deref(),
            Some("midnight")
        );
    })
    .await;
}

#[tokio::test]
async fn saves_go_one_at_a_time_and_what_waits_is_sent_after() {
    limited(async {
        let rig = rig(themed(None, None)).await;
        rig.backend
            .w3
            .answer("update_appearance", themed(Some("midnight"), None));
        let hold = rig.backend.w3.hold_answer("update_appearance");
        let first = start(&rig, dark("midnight")).await;
        rig.backend
            .w3
            .answer("update_appearance", themed(Some("midnight"), Some("taxi")));
        // As holding an arrow key over the grid.
        for id in ["sherbet", "chalkboard", "taxi"] {
            let _queued = start(&rig, light(id)).await;
        }
        assert_eq!(saves(&rig), 1);
        assert_eq!(shown_theme(&rig, ThemeMode::Light).as_deref(), Some("taxi"));
        // Shown, and not yet the server's: an app keeps it only once this clears.
        assert!(rig.core.appearance().saving);
        hold.send(()).unwrap();
        first.await.unwrap().unwrap();
        assert_eq!(saves(&rig), 2);
        assert_eq!(sent(&rig), json!({ "lightTheme": "taxi" }));
        assert_eq!(
            shown_theme(&rig, ThemeMode::Dark).as_deref(),
            Some("midnight")
        );
        assert_eq!(shown_theme(&rig, ThemeMode::Light).as_deref(), Some("taxi"));
        assert!(!rig.core.appearance().save_failed);
        assert!(!rig.core.appearance().saving);
    })
    .await;
}

#[tokio::test]
async fn a_save_refused_with_picks_waiting_goes_again_with_them() {
    limited(async {
        let rig = rig(themed(None, None)).await;
        let hold = rig.backend.w3.hold("update_appearance");
        let first = start(&rig, dark("midnight")).await;
        let _queued = start(&rig, light("taxi")).await;
        rig.backend.w3.fail_next("update_appearance", refused());
        rig.backend
            .w3
            .answer("update_appearance", themed(Some("midnight"), Some("taxi")));
        hold.send(()).unwrap();
        first.await.unwrap().unwrap();
        assert_eq!(saves(&rig), 2);
        assert_eq!(
            sent(&rig),
            json!({ "darkTheme": "midnight", "lightTheme": "taxi" })
        );
        assert!(!rig.core.appearance().save_failed);
    })
    .await;
}

#[tokio::test]
async fn try_again_sends_the_newest_of_what_was_refused() {
    limited(async {
        let rig = rig(themed(None, None)).await;
        let hold = rig.backend.w3.hold("update_appearance");
        rig.backend.w3.fail_always("update_appearance", refused());
        let first = start(&rig, dark("midnight")).await;
        let _queued = start(&rig, dark("ember")).await;
        hold.send(()).unwrap();
        assert!(first.await.unwrap().is_err());
        assert!(rig.core.appearance().save_failed);
        assert!(!rig.core.appearance().saving);
        assert_eq!(shown_theme(&rig, ThemeMode::Dark).as_deref(), Some("ember"));
        rig.backend.w3.always_errors.lock().unwrap().clear();
        rig.core.retry_appearance_save().await.unwrap();
        assert_eq!(sent(&rig), json!({ "darkTheme": "ember" }));
        assert!(!rig.core.appearance().save_failed);
    })
    .await;
}

#[tokio::test]
async fn going_back_to_the_saved_value_leaves_nothing_to_save() {
    limited(async {
        let rig = rig(themed(None, None)).await;
        rig.backend.w3.fail_next("update_appearance", refused());
        assert!(rig.core.update_appearance(dark("midnight")).await.is_err());
        rig.core
            .update_appearance(AppearancePatch {
                dark_theme: Some(ThemePick::Custom),
                ..AppearancePatch::default()
            })
            .await
            .unwrap();
        assert_eq!(saves(&rig), 1);
        assert!(!rig.core.appearance().save_failed);
        assert_eq!(shown_theme(&rig, ThemeMode::Dark), None);

        // The same while the save is on its way: nothing follows it.
        let hold = rig.backend.w3.hold("update_appearance");
        rig.backend
            .w3
            .answer("update_appearance", themed(Some("midnight"), None));
        let first = start(&rig, dark("midnight")).await;
        let _ember = start(&rig, dark("ember")).await;
        let _back = start(&rig, dark("midnight")).await;
        hold.send(()).unwrap();
        first.await.unwrap().unwrap();
        assert_eq!(saves(&rig), 2);
        assert!(!rig.core.appearance().save_failed);
    })
    .await;
}

#[tokio::test]
async fn signing_out_drops_what_waits_to_be_saved() {
    limited(async {
        let rig = rig(themed(None, None)).await;
        let hold = rig.backend.w3.hold("update_appearance");
        let first = start(&rig, dark("midnight")).await;
        let _queued = start(&rig, light("taxi")).await;
        rig.core.sign_out().await.unwrap();
        hold.send(()).unwrap();
        assert!(first.await.unwrap().is_err());
        assert_eq!(saves(&rig), 1);
        assert!(!rig.core.appearance().save_failed);
    })
    .await;
}

/// On a server without themes, a newer accent takes an unsaved color's place: the server would
/// let the color win.
#[tokio::test]
async fn a_newer_accent_replaces_an_unsaved_color() {
    limited(async {
        let rig = rig(appearance_json("dark", "purple", "minimal")).await;
        rig.backend.w3.fail_next("update_appearance", refused());
        let color = AppearancePatch {
            base: Some(rgb("#123456")),
            ..AppearancePatch::default()
        };
        assert!(rig.core.update_appearance(color).await.is_err());
        let accent = AppearancePatch {
            accent: Some(AccentColor::Rose),
            ..AppearancePatch::default()
        };
        assert_eq!(send(&rig, accent).await, json!({ "accentColor": "rose" }));
    })
    .await;
}

#[tokio::test]
async fn the_accent_line_is_not_about_the_persons_one_color() {
    let mut row = themed(None, None);
    row["customDark"] =
        json!({ "base": "#112233", "accent": "#112233", "tint": 2.5, "shade": "normal" });
    row["customLight"] =
        json!({ "base": "#ffffff", "accent": "#fffffe", "tint": 2.5, "shade": "normal" });
    let rig = rig(row).await;
    let shown = rig.core.appearance().appearance;
    assert_eq!(shown.stored_accent_note(ThemeMode::Dark), None);
    assert!(shown.stored_accent_note(ThemeMode::Light).is_some());
}

#[tokio::test]
async fn an_unknown_theme_of_the_other_mode_draws_its_custom_look() {
    let mut row = themed(None, Some("from-the-future"));
    row["customLight"] =
        json!({ "base": "#abcdef", "accent": "#010203", "tint": 2.6, "shade": "rich" });
    let rig = rig(row).await;
    assert_eq!(
        rig.core.appearance().appearance.look(ThemeMode::Light),
        ThemeLook::Custom {
            look: look("#abcdef", "#010203")
        }
    );
}

/// The served color is of the mode the server has, not of one picked a moment ago.
#[tokio::test]
async fn a_mode_switched_on_the_way_does_not_draw_the_other_modes_color() {
    limited(async {
        for custom in [false, true] {
            let mut row = themed(Some("from-the-future"), None);
            row["themeMode"] = json!("light");
            row["baseColor"] = json!("#00ff00");
            if custom {
                row["customDark"] =
                    json!({ "base": "#abcdef", "accent": "#010203", "tint": 2.6, "shade": "rich" });
            }
            let rig = rig(row).await;
            let hold = rig.backend.w3.hold("update_appearance");
            let pick = AppearancePatch {
                mode: Some(ThemeMode::Dark),
                ..AppearancePatch::default()
            };
            let first = start(&rig, pick).await;
            let expected = if custom {
                ThemeLook::Custom {
                    look: look("#abcdef", "#010203"),
                }
            } else {
                ThemeLook::Color {
                    base: rgb("#112233"),
                    intensity: ThemeIntensity::Balanced,
                }
            };
            assert_eq!(
                rig.core.appearance().appearance.look(ThemeMode::Dark),
                expected
            );
            hold.send(()).unwrap();
            first.await.unwrap().unwrap();
        }
    })
    .await;
}
