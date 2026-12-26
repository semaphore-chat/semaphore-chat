//! The app's zoom: one setting on this device, drawn by every window.

use super::AppRoot;
use gpui_kit::*;
use semaphore_ui::zoom;

/// What the View menu and its keys ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZoomStep {
    In,
    Out,
    Reset,
}

impl AppRoot {
    pub(crate) fn step_zoom(&mut self, step: ZoomStep, cx: &mut Context<Self>) {
        let now = self.settings().zoom_percent;
        let next = match step {
            ZoomStep::In => zoom::step_in(now),
            ZoomStep::Out => zoom::step_out(now),
            ZoomStep::Reset => zoom::DEFAULT_ZOOM,
        };
        self.set_zoom(next, cx);
    }

    /// Saves the zoom and draws every window, and the Appearance tab, at it.
    pub(crate) fn set_zoom(&mut self, percent: u16, cx: &mut Context<Self>) {
        let percent = zoom::nearest(percent);
        if percent == self.settings().zoom_percent {
            return;
        }
        self.update_settings(cx, |settings| settings.zoom_percent = percent);
        let tab = self.appearance_tab(cx);
        // Deferred: this may run inside the window's own update, and a window's bounds observers
        // update this root.
        cx.defer(move |cx| {
            for window in cx.windows() {
                window
                    .update(cx, |_, window, cx| {
                        window.set_ui_zoom(zoom::factor(percent), cx);
                        if let Some(tab) = &tab {
                            tab.update(cx, |tab, cx| tab.set_zoom(percent, window, cx));
                        }
                    })
                    .ok();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root::inbox::tests::{RecordingNotifier, test_config};
    use crate::settings::SettingsStore;
    use core::prelude::v1::test;
    use semaphore_ui::settings::AppearanceEvent;
    use std::sync::Arc;

    /// The whole app, as it starts: the saved zoom is drawn at once, and the keys' steps and the
    /// Appearance tab's choice move the window and the setting together, with no server at all.
    #[gpui_kit::test]
    fn the_app_applies_saves_and_steps_its_zoom(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            semaphore_ui::theme::init(cx);
            semaphore_ui::messages::init(cx);
        });
        let dir = std::env::temp_dir().join(format!("semaphore-zoom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), r#"{"zoom_percent": 150}"#).unwrap();
        let mut config = test_config(Arc::new(RecordingNotifier::default()));
        config.data_dir = dir.clone();
        config.settings = SettingsStore::load(&dir);
        let size = gpui_kit::size(px(900.), px(800.));
        let (window, root) = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size,
                })),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| AppRoot::new(config, window, cx))
            })
            .expect("window")
        });
        let check = |cx: &mut TestAppContext, percent: u16| {
            cx.run_until_parked();
            let zoom = cx
                .update_window(window, |_, window, _| window.ui_zoom())
                .unwrap();
            let saved = SettingsStore::load(&dir).get().zoom_percent;
            assert_eq!((zoom, saved), (f32::from(percent) / 100., percent));
        };
        check(cx, 150);

        root.update(cx, |root, cx| root.step_zoom(ZoomStep::In, cx));
        check(cx, 175);
        root.update(cx, |root, cx| root.step_zoom(ZoomStep::Out, cx));
        root.update(cx, |root, cx| root.step_zoom(ZoomStep::Out, cx));
        check(cx, 125);
        root.update(cx, |root, cx| root.step_zoom(ZoomStep::Reset, cx));
        check(cx, 100);

        // The settings screen's own event, through its subscription.
        let tab = cx
            .update_window(window, |_, window, cx| {
                root.update(cx, |root, cx| {
                    // No core, as before the services are up.
                    root.server_root
                        .update(cx, |server, _| server.services = None);
                    root.build_account(window, cx);
                    root.appearance_tab(cx).expect("the settings screen")
                })
            })
            .unwrap();
        tab.update(cx, |_, cx| cx.emit(AppearanceEvent::SetZoom(67)));
        check(cx, 67);

        // The window is saved as the desktop has it, to open again the same size.
        cx.update_window(window, |_, window, cx| {
            root.update(cx, |root, cx| root.save_window_state(window, cx))
        })
        .unwrap();
        let saved = SettingsStore::load(&dir).get().window.clone().unwrap();
        assert_eq!(
            saved,
            crate::desktop::remembered(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size,
            }))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
