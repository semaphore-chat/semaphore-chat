//! The desktop app's logs: stderr as before, plus rotating files under `<data dir>/logs`.
//!
//! The logger itself is [`semaphore_logfiles`]: the rotating files, redaction, private
//! permissions, debug mode, retention and export are shared with the mobile clients. This module
//! adds the desktop's stderr echo, the build's default level (`SEMAPHORE_PACKAGED=1` defaults to
//! info, a checkout to warn) and the single-instance attachment point.

use log::{Level, LevelFilter};
use semaphore_logfiles::{Echo, Logger};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

pub use semaphore_logfiles::{
    APP_FILES, APP_LOG, APP_MAX_BYTES, CRASH_PREFIX, CRASH_SUFFIX, DEBUG_DURATION, DEBUG_FILE,
    LOG_DEPENDENCIES_VAR, LOGS_DIR, MAX_AGE, VOICE_FILES, VOICE_LOG, VOICE_MAX_BYTES, VOICE_TARGET,
    create_private_dir, debug_until, export_file_name, export_zip, private_file_options, set_debug,
};

/// Where the logs go for a given data directory.
pub fn logs_dir(data_dir: &Path) -> PathBuf {
    semaphore_logfiles::logs_dir(data_dir)
}

/// The level a build with no `SEMAPHORE_LOG` uses: info in a package, warn from a checkout.
pub fn default_level() -> LevelFilter {
    if option_env!("SEMAPHORE_PACKAGED") == Some("1") {
        LevelFilter::Info
    } else {
        LevelFilter::Warn
    }
}

/// The level `SEMAPHORE_LOG` asked for, or the default when it is unset or unreadable.
pub fn level_from_env() -> LevelFilter {
    semaphore_logfiles::level_from_env(default_level())
}

/// The level `SEMAPHORE_LOG` asked for, or the default when it is unset or unreadable.
pub fn level_for(asked: Option<&str>) -> LevelFilter {
    semaphore_logfiles::level_for(asked, default_level())
}

/// The installed logger, so the files can be attached once this process knows it is the app.
static SINK: OnceLock<Logger> = OnceLock::new();

/// Installs the logger, writing to stderr only. `SEMAPHORE_LOG` stays as it was: stderr gets the
/// same lines in the same format. The files join with [`attach_files`], once this process holds
/// the single-instance lock: a second launch that only hands its link over must not write into,
/// or rotate, the running app's files.
///
/// `debug_until` comes from [`debug_until`] at start, so debug mode survives a restart inside its
/// 24 hours. Returns the level now in effect.
pub fn init(logs_dir: &Path, debug_until: Option<SystemTime>) -> LevelFilter {
    let level = level_from_env();
    let dependencies = std::env::var(LOG_DEPENDENCIES_VAR).is_ok_and(|value| value == "1");
    let sink = SINK.get_or_init(|| {
        Logger::new(
            Arc::new(StderrEcho),
            logs_dir.to_path_buf(),
            level,
            dependencies,
            debug_until,
        )
    });
    if semaphore_logfiles::install(sink) {
        sink.effective_level()
    } else {
        level
    }
}

/// Starts writing the files under `<data_dir>/logs`, when the directory allows it. Once only.
pub fn attach_files(data_dir: &Path) {
    if let Some(sink) = SINK.get() {
        sink.attach(&logs_dir(data_dir));
    }
}

/// The level the logger is filtering at now, debug mode included.
pub fn current_level() -> LevelFilter {
    SINK.get()
        .map(Logger::effective_level)
        .unwrap_or_else(level_from_env)
}

/// One line on stderr. Never panics: `eprintln!` does on a closed stderr (EPIPE), and a logger
/// must not take the app down.
pub fn stderr_line(line: std::fmt::Arguments<'_>) {
    let mut stderr = std::io::stderr().lock();
    let _ = stderr.write_fmt(line);
    let _ = stderr.write_all(b"\n");
}

/// Desktop console output: one line on stderr in the logger's format.
struct StderrEcho;

impl Echo for StderrEcho {
    fn line(&self, _: Level, line: std::fmt::Arguments<'_>) {
        stderr_line(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::{Level, Log as _, Record};
    use std::sync::Arc;

    #[test]
    fn the_level_comes_from_the_variable_and_falls_back() {
        assert_eq!(level_for(Some("debug")), LevelFilter::Debug);
        assert_eq!(level_for(Some("trace")), LevelFilter::Trace);
        assert_eq!(level_for(Some("off")), LevelFilter::Off);
        assert_eq!(level_for(Some("loud")), default_level());
        assert_eq!(level_for(None), default_level());
    }

    fn log_line(logger: &Logger, level: Level, target: &str, message: &str) {
        let text = message.to_owned();
        logger.log(
            &Record::builder()
                .args(format_args!("{text}"))
                .level(level)
                .target(target)
                .build(),
        );
    }

    /// `eprintln!` panics when stderr is a closed pipe; the sink must not. Run in a child whose
    /// stderr is a pipe with no reader, so every write fails with EPIPE.
    #[cfg(unix)]
    #[test]
    fn a_closed_stderr_never_panics_the_logger() {
        const CHILD: &str = "SEMAPHORE_LOG_TEST_CLOSED_STDERR";
        if std::env::var_os(CHILD).is_some() {
            let logs = std::env::temp_dir().join(format!(
                "semaphore-closed-stderr-test-{}",
                std::process::id()
            ));
            let logger = Logger::new(Arc::new(StderrEcho), logs, LevelFilter::Trace, false, None);
            log_line(&logger, Level::Error, "semaphore_app", "into a closed pipe");
            log_line(&logger, Level::Warn, "semaphore_app", "and again");
            return;
        }
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "logging::tests::a_closed_stderr_never_panics_the_logger",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .stdout(std::process::Stdio::null())
            .stderr(writer)
            .status()
            .unwrap();
        assert!(status.success(), "the child panicked: {status}");
    }
}
