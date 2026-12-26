//! While someone is signed in, `last-server` stays recent: the old desktop app reads its age
//! (`services::touch_last_server`), and a sign-in alone writes it, once per process.

use crate::services::touch_last_server;
use gpui_kit::*;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// How often to look. Short of the day the file may age, since the timer stands still while the
/// computer sleeps.
const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);

/// Looks every hour, for as long as `view` lives. `signed_in` gives the data directory while a
/// session is signed in, `None` otherwise.
pub(super) fn keep_fresh<V: 'static>(
    cx: &mut Context<V>,
    signed_in: impl Fn(&V, &App) -> Option<PathBuf> + 'static,
) {
    cx.spawn(async move |view, cx| {
        loop {
            cx.background_executor().timer(LOOK_EVERY).await;
            let Ok(data_dir) = view.update(cx, |view, cx| signed_in(view, cx)) else {
                return;
            };
            if let Some(data_dir) = data_dir {
                cx.background_executor()
                    .spawn(async move { touch_last_server(&data_dir, SystemTime::now()) })
                    .await;
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    // Not the `test` that GPUI's glob brings.
    use core::prelude::v1::test;

    struct Probe(Option<PathBuf>);

    #[gpui_kit::test]
    fn a_running_signed_in_app_keeps_last_server_recent(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("semaphore-in-use-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("last-server");
        std::fs::write(&file, "https://chat.example\n").unwrap();
        let old = SystemTime::now() - Duration::from_secs(40 * 24 * 60 * 60);
        let age_it = || {
            std::fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(old)
                .unwrap();
        };
        let modified = || std::fs::metadata(&file).unwrap().modified().unwrap();
        age_it();

        let probe = cx.new(|cx| {
            keep_fresh(cx, |probe: &Probe, _| probe.0.clone());
            Probe(None)
        });
        cx.run_until_parked();
        cx.executor().advance_clock(LOOK_EVERY);
        cx.run_until_parked();
        assert_eq!(modified(), old, "signed out: not in use");

        probe.update(cx, |probe, _| probe.0 = Some(dir.clone()));
        cx.executor().advance_clock(LOOK_EVERY);
        cx.run_until_parked();
        assert!(modified() > old, "signed in");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "https://chat.example\n"
        );

        // Less than a day old: left as it is. A day old: touched again.
        let now = modified();
        touch_last_server(&dir, now + Duration::from_secs(60));
        assert_eq!(modified(), now);
        let tomorrow = now + Duration::from_secs(25 * 60 * 60);
        touch_last_server(&dir, tomorrow);
        assert_eq!(modified(), tomorrow);

        // No file, none made.
        std::fs::remove_file(&file).unwrap();
        touch_last_server(&dir, tomorrow);
        assert!(!file.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
