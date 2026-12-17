//! The mobile clients' logs: the shared rotating files from `semaphore-logfiles`, a console echo
//! and the Kotlin-facing controls for Settings > About.
//!
//! Android installs the logger once from `NativeLib.nativeInit`, with logcat as the console
//! (tag `semaphore`) and `<filesDir>/logs` as the folder whose files are attached right there.
//! Every function exported below is safe before that: a debug toggle is stored in the logs folder
//! even before the files are attached, an export carries whatever log files exist, and a line
//! from Kotlin only reaches the installed logger (the `log` macros drop it when there is none).

use log::{Level, LevelFilter};
use semaphore_logfiles::{Echo, Logger};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// The base level, info as Android's logcat always used.
pub const BASE_LEVEL: LevelFilter = LevelFilter::Info;
/// Kotlin `android.util.Log` tags become records under this prefix, so the files treat them as
/// the app's own lines (never as a dependency to filter).
pub const ANDROID_TARGET_PREFIX: &str = "semaphore_android::";

/// The log target for one Kotlin tag: `semaphore_android::<Tag>`.
pub fn android_target(tag: &str) -> String {
    format!("{ANDROID_TARGET_PREFIX}{tag}")
}

/// The level a Kotlin `AppLog` line was written at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AndroidLogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl AndroidLogLevel {
    fn as_level(self) -> Level {
        match self {
            Self::Debug => Level::Debug,
            Self::Info => Level::Info,
            Self::Warn => Level::Warn,
            Self::Error => Level::Error,
        }
    }
}

/// Why a logging control failed. The reason is for a settings line or a log, never a crash.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum LoggingError {
    #[error("{reason}")]
    Failed { reason: String },
}

/// The logger's storage, so it can be moved from the creation closure into the process logger.
static SINK: OnceLock<Logger> = OnceLock::new();

/// The installed logger and the logs folder it was built for.
static STATE: OnceLock<State> = OnceLock::new();

struct State {
    logger: &'static Logger,
    logs_dir: PathBuf,
}

fn unix_seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Installs the logger over `logs_dir` and attaches the files there. Once only: a second call
/// with another folder keeps the first logger and its folder.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn init(logs_dir: &Path, echo: Arc<dyn Echo>) -> bool {
    let installed = install(logs_dir, echo);
    attach();
    installed
}

/// Installs the logger without attaching its files (tests use this to cover calls made first).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn install(logs_dir: &Path, echo: Arc<dyn Echo>) -> bool {
    let state = STATE.get_or_init(|| {
        let logger = SINK.get_or_init(|| {
            let debug_until = semaphore_logfiles::debug_until(logs_dir);
            let dependencies = std::env::var(semaphore_logfiles::LOG_DEPENDENCIES_VAR)
                .is_ok_and(|value| value == "1");
            Logger::new(
                echo,
                logs_dir.to_path_buf(),
                BASE_LEVEL,
                dependencies,
                debug_until,
            )
        });
        State {
            logger,
            logs_dir: logs_dir.to_path_buf(),
        }
    });
    semaphore_logfiles::install(state.logger)
}

/// Attaches the rotating files for the installed logger's folder. Once only.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn attach() {
    if let Some(state) = STATE.get() {
        state.logger.attach(&state.logs_dir);
    }
}

/// Turns debug logging on for 24 hours, or off. Returns the expiry in Unix seconds, or `None`
/// when off or before logging is installed.
#[uniffi::export]
pub fn set_debug_logging(on: bool) -> Result<Option<u64>, LoggingError> {
    let Some(state) = STATE.get() else {
        return Ok(None);
    };
    state
        .logger
        .set_debug(on)
        .map(|expiry| expiry.map(unix_seconds))
        .map_err(|error| LoggingError::Failed {
            reason: error.to_string(),
        })
}

/// When debug logging ends, in Unix seconds, or `None` when it is off (or not installed).
#[uniffi::export]
pub fn debug_logging_until() -> Option<u64> {
    let state = STATE.get()?;
    match semaphore_logfiles::debug_until(&state.logs_dir) {
        Some(expiry) => Some(unix_seconds(expiry)),
        None => {
            // An expired or removed file leaves the live logger at debug until refreshed.
            if state.logger.effective_level() > BASE_LEVEL {
                let _ = state.logger.set_debug(false);
            }
            None
        }
    }
}

/// The level the logger is filtering at now: `off`, `error`, `warn`, `info`, `debug` or `trace`.
#[uniffi::export]
pub fn current_log_level() -> String {
    let level = STATE
        .get()
        .map(|state| state.logger.effective_level())
        .unwrap_or(BASE_LEVEL);
    match level {
        LevelFilter::Off => "off",
        LevelFilter::Error => "error",
        LevelFilter::Warn => "warn",
        LevelFilter::Info => "info",
        LevelFilter::Debug => "debug",
        LevelFilter::Trace => "trace",
    }
    .to_owned()
}

/// The suggested export file name (`semaphore-logs-YYYYMMDD-HHMMSS.zip`, in UTC).
#[uniffi::export]
pub fn logs_export_file_name() -> String {
    semaphore_logfiles::export_file_name(SystemTime::now())
}

/// Writes a zip of the logs folder and `about` to `dest`. Works before the files are attached
/// (the zip then holds whatever log files are there); fails when logging was never installed.
#[uniffi::export]
pub fn export_logs(dest: String, about: String) -> Result<(), LoggingError> {
    let Some(state) = STATE.get() else {
        return Err(LoggingError::Failed {
            reason: "logging is not started".to_owned(),
        });
    };
    semaphore_logfiles::export_zip(&state.logs_dir, Path::new(&dest), &about).map_err(|error| {
        LoggingError::Failed {
            reason: error.to_string(),
        }
    })
}

/// Writes one line from Kotlin's `AppLog` into the shared logger, at the record's level and under
/// `semaphore_android::<tag>`. The logger filters it (debug stays out unless debug mode is on).
#[uniffi::export]
pub fn log_android_line(level: AndroidLogLevel, tag: String, message: String) {
    let target = android_target(&tag);
    let level = level.as_level();
    log::log!(target: &target, level, "{}", message);
}

/// Android console output: logcat with tag `semaphore` and the record's priority.
#[cfg(target_os = "android")]
pub(crate) struct LogcatEcho;

#[cfg(target_os = "android")]
impl Echo for LogcatEcho {
    fn line(&self, level: Level, line: std::fmt::Arguments<'_>) {
        use std::os::raw::{c_char, c_int};

        const TAG: &[u8] = b"semaphore\0";
        let priority = match level {
            Level::Error => android_log_sys::LogPriority::ERROR,
            Level::Warn => android_log_sys::LogPriority::WARN,
            Level::Info => android_log_sys::LogPriority::INFO,
            Level::Debug => android_log_sys::LogPriority::DEBUG,
            Level::Trace => android_log_sys::LogPriority::VERBOSE,
        } as c_int;
        let mut text = line.to_string().into_bytes();
        for byte in &mut text {
            if *byte == 0 {
                *byte = b' ';
            }
        }
        text.push(0);
        // SAFETY: both pointers are NUL-terminated and live through the call.
        unsafe {
            android_log_sys::__android_log_write(
                priority,
                TAG.as_ptr().cast::<c_char>(),
                text.as_ptr().cast::<c_char>(),
            );
        }
    }

    /// Kotlin's lines are already in logcat under their own tags (`AppLog`): files only.
    fn echoes(&self, target: &str) -> bool {
        !target.starts_with(ANDROID_TARGET_PREFIX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Mutex;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "semaphore-mobile-logging-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[derive(Default)]
    struct CaptureEcho(Mutex<Vec<(Level, String)>>);

    impl Echo for CaptureEcho {
        fn line(&self, level: Level, line: std::fmt::Arguments<'_>) {
            self.0.lock().unwrap().push((level, line.to_string()));
        }
    }

    #[test]
    fn kotlin_tags_become_our_own_target() {
        assert_eq!(
            android_target("SemaphoreRing"),
            "semaphore_android::SemaphoreRing"
        );
        assert!(android_target("Anything").starts_with("semaphore"));
    }

    #[test]
    fn logging_calls_work_before_the_files_are_attached() {
        let dir = TempDir::new();
        let echo = Arc::new(CaptureEcho::default());
        assert!(install(&dir.0, echo.clone()));

        log_android_line(
            AndroidLogLevel::Warn,
            "Probe".into(),
            "before attach".into(),
        );
        {
            let lines = echo.0.lock().unwrap();
            assert_eq!(lines[0].0, Level::Warn);
            assert_eq!(lines[0].1, "WARN semaphore_android::Probe: before attach");
        }
        assert!(!dir.0.join("semaphore.log").exists());

        let expiry = set_debug_logging(true).unwrap().expect("an expiry when on");
        assert!(expiry > unix_seconds(SystemTime::now()));
        assert_eq!(debug_logging_until(), Some(expiry));
        assert_eq!(current_log_level(), "debug");
        assert_eq!(set_debug_logging(false).unwrap(), None);
        assert_eq!(debug_logging_until(), None);
        assert_eq!(current_log_level(), "info");

        fs::write(dir.0.join("semaphore.log"), "existing line\n").unwrap();
        let dest = dir.0.join("export.zip");
        export_logs(dest.to_string_lossy().into_owned(), "about\n".into()).unwrap();
        assert!(dest.is_file());
        assert!(!dir.0.join("voice.log").exists());

        let name = logs_export_file_name();
        assert!(name.starts_with("semaphore-logs-") && name.ends_with(".zip"));
        assert_eq!(name.len(), "semaphore-logs-20261216-120000.zip".len());
    }
}
