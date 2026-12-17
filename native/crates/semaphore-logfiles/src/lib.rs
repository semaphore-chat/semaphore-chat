//! Shared log files for the clients: rotating files under `<data dir>/logs`, debug mode and
//! export.
//!
//! - `semaphore.log` and `voice.log` are size-capped and rotated by hand: five app files of 2 MiB
//!   and three voice files of 512 KiB. `.1` is the previous file, `.2` the one before it.
//! - A directory that can't be written (read-only, a full disk, no permission) turns the files off
//!   and says so on the console once: start-up carries on, because a log is a diagnostic, not a
//!   feature.
//! - Every line is one line, with a UTC timestamp, and goes through [`semaphore_core::redact`]:
//!   tokens, passwords, invite codes and URL query strings never reach the file. Message text is
//!   never logged anywhere to begin with.
//! - Every line, on the console and in both files, is also passed through
//!   [`semaphore_core::redact::redact_addresses`]:
//!   network addresses are redacted from every target before the line is written.
//! - The logs folder is private to the user (0700) and its files 0600, on Unix.
//! - With `SEMAPHORE_LOG=debug` or `trace`, the files keep dependencies' lines at info and above;
//!   `SEMAPHORE_LOG_DEPENDENCIES=1` keeps all of them. The console always gets everything enabled.
//! - Voice events (`target: "voice"`) are the native counterpart of Electron's `voiceLog.ts`;
//!   they go to `voice.log` and to the console, and not to `semaphore.log`.
//! - Debug logging is a `debug-until` file holding a Unix timestamp in seconds: on for 24 hours,
//!   raising the logger to debug at once; off removes it. The expiry is checked only for debug and
//!   trace records, so info and above pay nothing.
//! - Rotated archives and crash reports older than 14 days are removed when files are attached and
//!   after each rotation; the current log and the newest crash report are always kept.
//! - [`export_zip`] writes the logs, crash reports and an `about.txt` to a zip, atomically next to
//!   its destination.

use log::{Level, LevelFilter, Log, Metadata, Record};
use semaphore_core::redact::redact_addresses;
use std::fmt::Arguments;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// The folder under the data directory that holds the logs and crash reports.
pub const LOGS_DIR: &str = "logs";
/// The app log's stem: `semaphore.log`, `semaphore.1.log`, ...
pub const APP_LOG: &str = "semaphore";
/// The voice event log's stem: `voice.log`, `voice.1.log`, ...
pub const VOICE_LOG: &str = "voice";
/// How many app log files are kept, the current one included.
pub const APP_FILES: usize = 5;
/// The app log's size cap, per file.
pub const APP_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// How many voice log files are kept, the current one included.
pub const VOICE_FILES: usize = 3;
/// The voice log's size cap, per file. Voice events are rare; this holds days of them.
pub const VOICE_MAX_BYTES: u64 = 512 * 1024;
/// The `log` target that puts a line in the voice log.
pub const VOICE_TARGET: &str = "voice";
/// The variable that keeps every dependency's debug and trace lines in the files too.
pub const LOG_DEPENDENCIES_VAR: &str = "SEMAPHORE_LOG_DEPENDENCIES";
/// The file that marks debug logging active, holding a Unix timestamp in seconds.
pub const DEBUG_FILE: &str = "debug-until";
/// How long debug logging stays on when switched on.
pub const DEBUG_DURATION: Duration = Duration::from_secs(24 * 60 * 60);
/// How long rotated archives and crash reports are kept.
pub const MAX_AGE: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// Every crash report's name starts with this.
pub const CRASH_PREFIX: &str = "crash-";
/// Every crash report's name ends with this.
pub const CRASH_SUFFIX: &str = ".txt";

/// Where the logs go for a given data directory.
pub fn logs_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(LOGS_DIR)
}

/// The level `asked` names, or `default` when it is unset or unreadable.
pub fn level_for(asked: Option<&str>, default: LevelFilter) -> LevelFilter {
    asked
        .and_then(|level| level.parse().ok())
        .unwrap_or(default)
}

/// The level `SEMAPHORE_LOG` asked for, or `default` when it is unset or unreadable.
pub fn level_from_env(default: LevelFilter) -> LevelFilter {
    level_for(std::env::var("SEMAPHORE_LOG").ok().as_deref(), default)
}

/// Where console lines go: stderr on desktop, logcat on Android.
pub trait Echo: Send + Sync {
    /// Writes one line at `level` without a trailing newline, formatted as `format_args!` gives
    /// it. The line itself already carries the level; this is for consoles such as logcat that
    /// choose a priority per record.
    fn line(&self, level: Level, line: Arguments<'_>);

    /// Whether records from `target` go to the console. A target whose lines the console already
    /// has (Kotlin's own lines, written to logcat before they reach the files) says no.
    fn echoes(&self, _target: &str) -> bool {
        true
    }
}

/// The installed process logger, so a runtime debug toggle reaches its level at once.
static PROCESS_LOGGER: OnceLock<&'static Logger> = OnceLock::new();

/// The logger, its console echo and its files.
pub struct Logger {
    echo: Arc<dyn Echo>,
    logs_dir: PathBuf,
    /// The configured level, before debug mode.
    base: LevelFilter,
    /// The effective level now, as `filter_rank` of a [`LevelFilter`].
    level: AtomicUsize,
    /// When debug mode ends, in Unix seconds; 0 when it is off.
    debug_until: AtomicU64,
    /// `SEMAPHORE_LOG_DEPENDENCIES=1`: dependencies' debug and trace lines go to the files too.
    /// Otherwise the files keep them at info and above, whatever `SEMAPHORE_LOG` says: a debug
    /// run would fill the capped files with HTTP and TLS internals in minutes.
    dependencies: bool,
    files: OnceLock<Files>,
}

struct Files {
    app: Mutex<RotatingFile>,
    voice: Mutex<RotatingFile>,
}

/// One file family: the current file and its older copies.
struct RotatingFile {
    dir: PathBuf,
    stem: &'static str,
    keep: usize,
    cap: u64,
    file: Option<File>,
    len: u64,
}

/// What each family keeps, for the real app and for tests with small files.
#[derive(Clone, Copy)]
struct Sizes {
    app: (usize, u64),
    voice: (usize, u64),
}

const DEFAULT_SIZES: Sizes = Sizes {
    app: (APP_FILES, APP_MAX_BYTES),
    voice: (VOICE_FILES, VOICE_MAX_BYTES),
};

fn filter_rank(filter: LevelFilter) -> usize {
    match filter {
        LevelFilter::Off => 0,
        LevelFilter::Error => 1,
        LevelFilter::Warn => 2,
        LevelFilter::Info => 3,
        LevelFilter::Debug => 4,
        LevelFilter::Trace => 5,
    }
}

fn filter_from_rank(rank: usize) -> LevelFilter {
    match rank {
        0 => LevelFilter::Off,
        1 => LevelFilter::Error,
        2 => LevelFilter::Warn,
        3 => LevelFilter::Info,
        4 => LevelFilter::Debug,
        _ => LevelFilter::Trace,
    }
}

fn unix_seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Writes or removes `<logs_dir>/debug-until`. On returns `now + 24h`; off returns `None`.
fn write_debug_file(logs_dir: &Path, on: bool) -> io::Result<Option<SystemTime>> {
    let path = logs_dir.join(DEBUG_FILE);
    if !on {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        };
    }
    create_private_dir(logs_dir)?;
    let expiry_secs = unix_seconds(SystemTime::now()) + DEBUG_DURATION.as_secs();
    let mut file = private_file_options()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)?;
    make_private(&file);
    file.write_all(format!("{expiry_secs}\n").as_bytes())?;
    Ok(Some(UNIX_EPOCH + Duration::from_secs(expiry_secs)))
}

/// Turns debug logging on for 24 hours, or off by removing the file. Returns the expiry now in
/// force (`None` when off). The installed logger, if any, changes level at once.
pub fn set_debug(logs_dir: &Path, on: bool) -> io::Result<Option<SystemTime>> {
    let expiry = write_debug_file(logs_dir, on)?;
    if let Some(logger) = PROCESS_LOGGER.get() {
        logger.apply_debug_expiry(expiry);
    }
    Ok(expiry)
}

fn debug_until_at(logs_dir: &Path, now: SystemTime) -> Option<SystemTime> {
    let path = logs_dir.join(DEBUG_FILE);
    let text = std::fs::read_to_string(&path).ok()?;
    let expiry_secs: u64 = text.trim().parse().ok()?;
    let expiry = UNIX_EPOCH.checked_add(Duration::from_secs(expiry_secs))?;
    // Past, or further ahead than one debug period can reach (a clock that was wrong when it was
    // turned on): off, and the file goes.
    let now_secs = unix_seconds(now);
    if now_secs >= expiry_secs || expiry_secs > now_secs.saturating_add(DEBUG_DURATION.as_secs()) {
        let _ = std::fs::remove_file(&path);
        return None;
    }
    Some(expiry)
}

/// When debug logging ends, or `None` when the file is missing, unreadable, invalid or expired.
/// An expired file is removed.
pub fn debug_until(logs_dir: &Path) -> Option<SystemTime> {
    debug_until_at(logs_dir, SystemTime::now())
}

/// The suggested export file name, `semaphore-logs-YYYYMMDD-HHMMSS.zip` in UTC.
pub fn export_file_name(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    let (year, month, day) = civil_from_days((secs / 86_400) as i64);
    let rest = secs % 86_400;
    format!(
        "semaphore-logs-{year:04}{month:02}{day:02}-{:02}{:02}{:02}.zip",
        rest / 3_600,
        (rest % 3_600) / 60,
        rest % 60
    )
}

impl Logger {
    /// Builds the logger. `base` is the configured level, raised to debug while `debug_until` is
    /// in the future. `dependencies` keeps dependencies' debug and trace lines in the files.
    pub fn new(
        echo: Arc<dyn Echo>,
        logs_dir: PathBuf,
        base: LevelFilter,
        dependencies: bool,
        debug_until: Option<SystemTime>,
    ) -> Self {
        let now = unix_seconds(SystemTime::now());
        let debug = debug_until
            .map(unix_seconds)
            .filter(|&expiry| expiry > now)
            .unwrap_or(0);
        let effective = if debug != 0 {
            base.max(LevelFilter::Debug)
        } else {
            base
        };
        Self {
            echo,
            logs_dir,
            base,
            level: AtomicUsize::new(filter_rank(effective)),
            debug_until: AtomicU64::new(debug),
            dependencies,
            files: OnceLock::new(),
        }
    }

    /// The level in effect now, debug mode included.
    pub fn effective_level(&self) -> LevelFilter {
        filter_from_rank(self.level.load(Ordering::Acquire))
    }

    /// The level the macros must let through: info always passes the gate so the voice target's
    /// info lines can reach `voice.log` at the warn default.
    fn max_level(&self) -> LevelFilter {
        self.effective_level().max(LevelFilter::Info)
    }

    fn is_process(&self) -> bool {
        PROCESS_LOGGER
            .get()
            .is_some_and(|logger| std::ptr::eq(*logger, self))
    }

    /// Turns debug logging on or off in this logger's own logs folder, updating this logger at
    /// once.
    pub fn set_debug(&self, on: bool) -> io::Result<Option<SystemTime>> {
        let expiry = write_debug_file(&self.logs_dir, on)?;
        self.apply_debug_expiry(expiry);
        Ok(expiry)
    }

    fn apply_debug_expiry(&self, expiry: Option<SystemTime>) {
        let now = unix_seconds(SystemTime::now());
        let secs = expiry
            .map(unix_seconds)
            .filter(|&expiry| expiry > now)
            .unwrap_or(0);
        self.debug_until.store(secs, Ordering::Release);
        self.refresh_effective();
    }

    fn refresh_effective(&self) {
        // Another thread can change the expiry between the read and the stores (debug turned on
        // again in the second it expired): go round until the level matches what was read.
        loop {
            let expiry = self.debug_until.load(Ordering::Acquire);
            let effective = if expiry != 0 {
                self.base.max(LevelFilter::Debug)
            } else {
                self.base
            };
            self.level.store(filter_rank(effective), Ordering::Release);
            if self.is_process() {
                log::set_max_level(effective.max(LevelFilter::Info));
            }
            if self.debug_until.load(Ordering::Acquire) == expiry {
                return;
            }
        }
    }

    /// Starts writing the files under `dir` with the real app sizes, once only, removing old
    /// archives and crash reports.
    pub fn attach(&self, dir: &Path) {
        self.attach_with_sizes(dir, DEFAULT_SIZES);
    }

    fn attach_with_sizes(&self, dir: &Path, sizes: Sizes) {
        self.files.get_or_init(|| {
            let files = Files {
                app: Mutex::new(RotatingFile::open(
                    dir,
                    APP_LOG,
                    sizes.app.0,
                    sizes.app.1,
                    &self.echo,
                )),
                voice: Mutex::new(RotatingFile::open(
                    dir,
                    VOICE_LOG,
                    sizes.voice.0,
                    sizes.voice.1,
                    &self.echo,
                )),
            };
            let now = SystemTime::now();
            prune_archives(dir, APP_LOG, now);
            prune_archives(dir, VOICE_LOG, now);
            prune_crash_reports(dir, now);
            files
        });
    }

    #[cfg(test)]
    fn writing_files(&self) -> (bool, bool) {
        match self.files.get() {
            Some(files) => (
                files.app.lock().unwrap().file.is_some(),
                files.voice.lock().unwrap().file.is_some(),
            ),
            None => (false, false),
        }
    }

    /// Whether a line goes to the files: ours at any enabled level, a dependency's at info and
    /// above unless asked.
    fn to_file(&self, record: &Record) -> bool {
        is_ours(record.target()) || self.dependencies || record.level() <= Level::Info
    }

    fn enabled_at(&self, metadata: &Metadata, now: SystemTime) -> bool {
        let level = metadata.level();
        if level <= Level::Info {
            // Voice events are always written, at info and above, whatever SEMAPHORE_LOG says: a
            // packaged build's defaults must not hide the one log that explains a call.
            return level <= self.effective_level()
                || (metadata.target() == VOICE_TARGET && level <= Level::Info);
        }
        self.debug_or_trace_allowed(metadata, now)
    }

    fn debug_or_trace_allowed(&self, metadata: &Metadata, now: SystemTime) -> bool {
        let level = metadata.level();
        if level <= self.base {
            return true;
        }
        // Debug mode raises the level to debug, never to trace, and only for our own targets:
        // dependencies' debug lines would flood the console (stderr, logcat) for 24 hours.
        // `SEMAPHORE_LOG_DEPENDENCIES=1` lets them through.
        if level > Level::Debug {
            return false;
        }
        if !self.dependencies && !is_ours(metadata.target()) {
            return false;
        }
        if self.effective_level() < LevelFilter::Debug {
            return false;
        }
        let expiry = self.debug_until.load(Ordering::Acquire);
        if expiry == 0 {
            return false;
        }
        if unix_seconds(now) < expiry {
            return true;
        }
        // The 24 hours are up: clear it for good and drop the level back.
        if self
            .debug_until
            .compare_exchange(expiry, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.refresh_effective();
            let _ = debug_until(&self.logs_dir);
        }
        false
    }
}

/// Our own targets: the app's crates, the voice log and the rigs.
fn is_ours(target: &str) -> bool {
    target == VOICE_TARGET || target.starts_with("semaphore") || target.starts_with("rig_")
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        if metadata.level() <= Level::Info {
            // Info and above use only the atomic level: no clock or file read.
            let level = metadata.level();
            return level <= self.effective_level()
                || (metadata.target() == VOICE_TARGET && level <= Level::Info);
        }
        self.enabled_at(metadata, SystemTime::now())
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        // The console keeps the format it had before there were files.
        let redacted = semaphore_core::redact::redact(&record.args().to_string());
        // Addresses are redacted before the line breaks are escaped: a literal `n` before an
        // address would otherwise hide it. Every target: libwebrtc's own lines (target
        // `libwebrtc…`) print ICE candidates.
        let message = one_line(&redact_addresses(&redacted));
        if self.echo.echoes(record.target()) {
            self.echo.line(
                record.level(),
                format_args!("{} {}: {}", record.level(), record.target(), message),
            );
        }
        let Some(files) = self.files.get() else {
            return;
        };
        if !self.to_file(record) {
            return;
        }
        let line = format!(
            "{} {:<5} {}: {}",
            timestamp(SystemTime::now()),
            record.level(),
            record.target(),
            message
        );
        let file = if record.target() == VOICE_TARGET {
            &files.voice
        } else {
            &files.app
        };
        file.lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .write_line(&line, &self.echo);
    }

    fn flush(&self) {}
}

/// Installs `logger` as the process logger and sets the macros' gate. Once only: returns false
/// when another logger is already installed.
pub fn install(logger: &'static Logger) -> bool {
    if log::set_logger(logger).is_err() {
        return false;
    }
    let _ = PROCESS_LOGGER.set(logger);
    log::set_max_level(logger.max_level());
    true
}

/// Creates the logs folder (and its parents) private to this user: logs and crash reports say
/// which servers and channels were used. An existing folder is made private too.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let mode = std::fs::metadata(dir)?.permissions().mode() & 0o777;
        if mode != 0o700 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)
}

/// Options for a file only this user may read (0600 on Unix), created if missing.
pub fn private_file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
}

/// A file from an older build may still be world-readable: made private.
fn make_private(file: &File) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if file
            .metadata()
            .is_ok_and(|meta| meta.permissions().mode() & 0o077 != 0)
        {
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
    }
    #[cfg(not(unix))]
    let _ = file;
}

/// A message or panic text as one log line: embedded newlines are escaped.
fn one_line(text: &str) -> String {
    if !text.contains(['\n', '\r']) {
        return text.to_owned();
    }
    text.replace('\r', "").replace('\n', "\\n")
}

impl RotatingFile {
    /// Opens (or rotates) the current file. A failure is reported on the console and leaves the
    /// family off: the app runs without file logging.
    fn open(dir: &Path, stem: &'static str, keep: usize, cap: u64, echo: &Arc<dyn Echo>) -> Self {
        let mut file = Self {
            dir: dir.to_path_buf(),
            stem,
            keep: keep.max(1),
            cap: cap.max(1),
            file: None,
            len: 0,
        };
        if let Err(error) = create_private_dir(dir) {
            echo.line(
                Level::Warn,
                format_args!(
                    "semaphore-app: not writing the {stem} log: {error}; logging to stderr only"
                ),
            );
            return file;
        }
        let opened = private_file_options()
            .create(true)
            .append(true)
            .open(file.current());
        match opened {
            Ok(handle) => {
                make_private(&handle);
                file.len = handle.metadata().map(|meta| meta.len()).unwrap_or(0);
                file.file = Some(handle);
                if file.len >= file.cap {
                    file.rotate(echo);
                }
                file
            }
            Err(error) => {
                echo.line(
                    Level::Warn,
                    format_args!(
                        "semaphore-app: not writing the {} log at {}: {error}; logging to stderr only",
                        file.stem,
                        file.current().display()
                    ),
                );
                file
            }
        }
    }

    fn current(&self) -> PathBuf {
        self.dir.join(format!("{}.log", self.stem))
    }

    fn archive(&self, index: usize) -> PathBuf {
        self.dir.join(format!("{}.{index}.log", self.stem))
    }

    /// Writes one line, rotating first when it wouldn't fit. A write error (a full disk) turns the
    /// family off and says so once; nothing panics.
    fn write_line(&mut self, line: &str, echo: &Arc<dyn Echo>) {
        if self.file.is_none() {
            return;
        }
        let bytes = line.len() as u64 + 1;
        if self.len > 0 && self.len + bytes > self.cap {
            self.rotate(echo);
        }
        let Some(handle) = &mut self.file else {
            return;
        };
        if let Err(error) = handle
            .write_all(line.as_bytes())
            .and_then(|()| handle.write_all(b"\n"))
        {
            echo.line(
                Level::Error,
                format_args!(
                    "semaphore-app: writing the {} log failed: {error}; logging to stderr only",
                    self.stem
                ),
            );
            self.file = None;
            return;
        }
        self.len += bytes;
    }

    /// `semaphore.log` becomes `semaphore.1.log`, the older copies shift down, the oldest goes.
    ///
    /// If the current file can't be renamed (another process has it open on Windows, say), it is
    /// kept and appended to: never truncated, which would lose its lines. The size count starts
    /// over, so the next try comes after another file's worth rather than on every line.
    fn rotate(&mut self, echo: &Arc<dyn Echo>) {
        self.file = None;
        let mut truncate = true;
        if self.keep > 1 {
            let _ = std::fs::remove_file(self.archive(self.keep - 1));
            for index in (1..self.keep - 1).rev() {
                let from = self.archive(index);
                if from.exists() {
                    let _ = std::fs::rename(from, self.archive(index + 1));
                }
            }
            if let Err(error) = std::fs::rename(self.current(), self.archive(1))
                && error.kind() != std::io::ErrorKind::NotFound
            {
                echo.line(
                    Level::Warn,
                    format_args!(
                        "semaphore-app: rotating the {} log failed: {error}; appending to it",
                        self.stem
                    ),
                );
                truncate = false;
            }
        }
        let mut options = private_file_options();
        options.create(true);
        if truncate {
            options.write(true).truncate(true);
        } else {
            options.append(true);
        }
        match options.open(self.current()) {
            Ok(handle) => {
                make_private(&handle);
                self.file = Some(handle);
                self.len = 0;
            }
            Err(error) => {
                echo.line(
                    Level::Error,
                    format_args!(
                        "semaphore-app: rotating the {} log failed: {error}; logging to stderr only",
                        self.stem
                    ),
                );
            }
        }
        prune_archives(&self.dir, self.stem, SystemTime::now());
    }
}

fn older_than(modified: SystemTime, now: SystemTime, max_age: Duration) -> bool {
    now.duration_since(modified).is_ok_and(|age| age > max_age)
}

/// Deletes `stem.N.log` archives whose modified time is older than [`MAX_AGE`]. `stem.log` is the
/// current file and never matches.
fn prune_archives(dir: &Path, stem: &str, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let prefix = format!("{stem}.");
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(index) = name
            .strip_prefix(&prefix)
            .and_then(|rest| rest.strip_suffix(".log"))
        else {
            continue;
        };
        if index.is_empty() || !index.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        if index.parse::<usize>().is_ok_and(|index| index >= 1) {
            let path = entry.path();
            let modified = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .unwrap_or(UNIX_EPOCH);
            if older_than(modified, now, MAX_AGE) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// Deletes crash reports older than [`MAX_AGE`] except the newest one, whatever its age, so
/// finding the newest report keeps working.
fn prune_crash_reports(dir: &Path, now: SystemTime) {
    let mut reports: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(CRASH_PREFIX) && name.ends_with(CRASH_SUFFIX))
        })
        .collect();
    reports.sort();
    let _newest = reports.pop();
    for report in reports {
        let modified = std::fs::metadata(&report)
            .and_then(|meta| meta.modified())
            .unwrap_or(UNIX_EPOCH);
        if older_than(modified, now, MAX_AGE) {
            let _ = std::fs::remove_file(report);
        }
    }
}

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// Writes a deflated zip of every log file and crash report in `logs_dir`, plus `about.txt`, to
/// `dest`. The zip is written to a temporary file next to `dest` and renamed into place, so a
/// failed export leaves nothing half-written; the zip is private (0600 on Unix).
pub fn export_zip(logs_dir: &Path, dest: &Path, about: &str) -> io::Result<()> {
    let mut files = log_entries(logs_dir)?;
    files.sort();
    export_listed(logs_dir, &files, dest, about)
}

/// [`export_zip`] for names already listed: a name gone by the time it is read is skipped.
fn export_listed(logs_dir: &Path, files: &[String], dest: &Path, about: &str) -> io::Result<()> {
    let Some(file_name) = dest.file_name() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the export destination must name a file",
        ));
    };
    let parent = match dest.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let (tmp_path, tmp_file) = create_temp(parent, file_name)?;
    let result = (|| -> io::Result<()> {
        let mut zip = ZipWriter::new(tmp_file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file("about.txt", options)?;
        zip.write_all(about.as_bytes())?;
        for name in files {
            // A rotation can rename or remove a file between the listing and this read: skip it
            // rather than lose the whole export.
            let bytes = match std::fs::read(logs_dir.join(name)) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            zip.start_file(name, options)?;
            zip.write_all(&bytes)?;
        }
        let file = zip.finish()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        drop(file);
        std::fs::rename(&tmp_path, dest)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    result
}

fn log_entries(logs_dir: &Path) -> io::Result<Vec<String>> {
    let entries = match std::fs::read_dir(logs_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name == DEBUG_FILE {
            continue;
        }
        let is_log = name.ends_with(".log");
        let is_crash = name.starts_with(CRASH_PREFIX) && name.ends_with(CRASH_SUFFIX);
        if (is_log || is_crash) && entry.path().is_file() {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

fn create_temp(parent: &Path, file_name: &std::ffi::OsStr) -> io::Result<(PathBuf, File)> {
    loop {
        let mut tmp_name = std::ffi::OsString::from(".");
        tmp_name.push(file_name);
        tmp_name.push(format!(
            ".{}-{}.tmp",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let path = parent.join(tmp_name);
        match private_file_options()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

/// A UTC timestamp, `2026-11-13T12:34:56.789Z`, without a date crate.
fn timestamp(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    let (year, month, day) = civil_from_days((secs / 86_400) as i64);
    let rest = secs % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3_600,
        (rest % 3_600) / 60,
        rest % 60,
        since.subsec_millis()
    )
}

/// Days since 1970-01-01 to a civil date (Howard Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::Record;
    use std::collections::BTreeSet;
    use std::fs;
    use std::sync::atomic::AtomicU32;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "semaphore-log-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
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

    struct NoopEcho;

    impl Echo for NoopEcho {
        fn line(&self, _: Level, _: Arguments<'_>) {}
    }

    fn noop() -> Arc<dyn Echo> {
        Arc::new(NoopEcho)
    }

    #[derive(Default)]
    struct CaptureEcho(Mutex<Vec<String>>);

    impl Echo for CaptureEcho {
        fn line(&self, _: Level, line: Arguments<'_>) {
            self.0.lock().unwrap().push(line.to_string());
        }
    }

    /// A console that already has `semaphore_android::` lines, as logcat does.
    #[derive(Default)]
    struct SelectiveEcho(Mutex<Vec<String>>);

    impl Echo for SelectiveEcho {
        fn line(&self, _: Level, line: Arguments<'_>) {
            self.0.lock().unwrap().push(line.to_string());
        }

        fn echoes(&self, target: &str) -> bool {
            !target.starts_with("semaphore_android::")
        }
    }

    #[test]
    fn a_target_the_console_refuses_still_reaches_the_file() {
        let dir = TempDir::new();
        let console: Arc<SelectiveEcho> = Arc::default();
        let echo: Arc<dyn Echo> = console.clone();
        let logger = Logger::new(echo, dir.0.clone(), LevelFilter::Info, false, None);
        logger.attach_with_sizes(&dir.0, tiny(3, 1000));
        log_line(
            &logger,
            Level::Info,
            "semaphore_android::Push",
            "from kotlin",
        );
        log_line(&logger, Level::Info, "semaphore_mobile", "from rust");
        assert_eq!(
            *console.0.lock().unwrap(),
            ["INFO semaphore_mobile: from rust"]
        );
        let text = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert!(
            text.contains("semaphore_android::Push: from kotlin"),
            "{text}"
        );
        assert!(text.contains("semaphore_mobile: from rust"), "{text}");
    }

    #[cfg(unix)]
    fn chmod(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt as _;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn set_age(path: &Path, age: Duration) {
        let file = OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - age).unwrap();
    }

    /// Writes one record through the logger, as the installed logger would.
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

    fn logger_with_sizes(dir: &Path, level: LevelFilter, sizes: Sizes) -> Logger {
        let logger = Logger::new(noop(), dir.to_path_buf(), level, false, None);
        logger.attach_with_sizes(dir, sizes);
        logger
    }

    fn lines(dir: &Path, stem: &str) -> Vec<String> {
        let mut all = Vec::new();
        for index in (1..8).rev() {
            let path = dir.join(format!("{stem}.{index}.log"));
            if let Ok(text) = fs::read_to_string(path) {
                all.extend(text.lines().map(str::to_owned));
            }
        }
        let text = fs::read_to_string(dir.join(format!("{stem}.log"))).unwrap_or_default();
        all.extend(text.lines().map(str::to_owned));
        all
    }

    fn zip_entries(path: &Path) -> Vec<(String, Vec<u8>, CompressionMethod)> {
        let file = fs::File::open(path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut entries = Vec::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            let name = entry.name().unwrap().into_owned();
            let compression = entry.compression();
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
            entries.push((name, bytes, compression));
        }
        entries
    }

    // ---- The existing log file behaviour. ----

    #[test]
    fn timestamps_are_utc_and_exact() {
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        // 2024-02-29T12:34:56.789Z (a leap day).
        let leap = UNIX_EPOCH + Duration::from_millis(1_709_210_096_789);
        assert_eq!(timestamp(leap), "2024-02-29T12:34:56.789Z");
    }

    #[test]
    fn the_level_comes_from_the_variable_and_falls_back() {
        assert_eq!(
            level_for(Some("debug"), LevelFilter::Warn),
            LevelFilter::Debug
        );
        assert_eq!(
            level_for(Some("trace"), LevelFilter::Warn),
            LevelFilter::Trace
        );
        assert_eq!(level_for(Some("off"), LevelFilter::Warn), LevelFilter::Off);
        assert_eq!(
            level_for(Some("loud"), LevelFilter::Warn),
            LevelFilter::Warn
        );
        assert_eq!(level_for(None, LevelFilter::Info), LevelFilter::Info);
    }

    #[test]
    fn a_line_goes_to_the_console_and_the_current_file() {
        let dir = TempDir::new();
        let console: Arc<CaptureEcho> = Arc::default();
        let echo: Arc<dyn Echo> = console.clone();
        let logger = Logger::new(echo, dir.0.clone(), LevelFilter::Trace, false, None);
        logger.attach_with_sizes(&dir.0, tiny(3, 200));
        log_line(&logger, Level::Info, "semaphore_app", "hello from the test");
        assert!(logger.writing_files().0);
        assert_eq!(
            *console.0.lock().unwrap(),
            ["INFO semaphore_app: hello from the test"]
        );
        let text = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(
            text.contains("INFO  semaphore_app: hello from the test"),
            "{text}"
        );
        assert!(text.starts_with("20"), "{text}");
        assert!(text.contains("Z INFO  semaphore_app: hello"), "{text}");
    }

    #[test]
    fn rotation_happens_at_the_boundary_and_keeps_a_fixed_number() {
        let dir = TempDir::new();
        let logger = logger_with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 120));
        // Each line is longer than a third of the cap, so every second or third line rotates.
        for index in 0..12 {
            log_line(
                &logger,
                Level::Info,
                "semaphore_app",
                &format!("line-{index:02}-{}", "x".repeat(30)),
            );
        }
        assert!(dir.0.join("semaphore.log").exists());
        assert!(dir.0.join("semaphore.1.log").exists());
        assert!(dir.0.join("semaphore.2.log").exists());
        assert!(!dir.0.join("semaphore.3.log").exists(), "only three kept");
        // The newest file holds the last line, and no file is over its cap.
        let newest = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert!(newest.contains("line-11-"), "{newest}");
        for index in 0..3 {
            let path = if index == 0 {
                dir.0.join("semaphore.log")
            } else {
                dir.0.join(format!("semaphore.{index}.log"))
            };
            let len = fs::metadata(path).unwrap().len();
            assert!(len <= 120, "a file grew to {len} bytes");
        }
    }

    #[test]
    fn a_line_that_exactly_fills_the_cap_stays_in_that_file() {
        let dir = TempDir::new();
        let echo = noop();
        // Nine characters plus the newline is ten bytes: two fill a 20-byte cap exactly, and the
        // third write rotates before it lands.
        let mut file = RotatingFile::open(&dir.0, APP_LOG, 3, 20, &echo);
        file.write_line("012345678", &echo);
        file.write_line("abcdefghi", &echo);
        assert_eq!(file.len, 20, "the second line fit exactly");
        file.write_line("klmnopqrs", &echo);
        let current = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        let previous = fs::read_to_string(dir.0.join("semaphore.1.log")).unwrap();
        assert_eq!(current, "klmnopqrs\n");
        assert_eq!(previous, "012345678\nabcdefghi\n");
    }

    #[test]
    fn concurrent_writers_never_split_a_line() {
        let dir = TempDir::new();
        let logger = Arc::new(logger_with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 160)));
        let mut threads = Vec::new();
        for thread in 0..4 {
            let logger = logger.clone();
            threads.push(std::thread::spawn(move || {
                for line in 0..40 {
                    log_line(
                        &logger,
                        Level::Info,
                        "semaphore_app",
                        &format!("thread-{thread}: line-{line:02}"),
                    );
                }
            }));
        }
        for thread in threads {
            thread.join().unwrap();
        }
        let all = lines(&dir.0, "semaphore");
        assert!(!all.is_empty());
        for line in &all {
            assert!(line.starts_with("20"), "not a logged line: {line:?}");
            assert!(
                line.contains(" INFO  semaphore_app: thread-"),
                "a line was split: {line:?}"
            );
            let payload = line
                .split_once("semaphore_app: ")
                .expect("the target and its message")
                .1;
            let (thread, number) = payload.split_once(": line-").expect("intact payload");
            assert!(thread.starts_with("thread-"), "{line:?}");
            assert_eq!(number.len(), 2, "{line:?}");
        }
        // Rotation may drop old lines, but nothing is written twice.
        let mut seen = BTreeSet::new();
        for line in &all {
            assert!(seen.insert(line.clone()), "duplicated {line:?}");
        }
    }

    #[test]
    fn a_read_only_directory_leaves_start_up_alone() {
        let dir = TempDir::new();
        let logs = dir.0.join(LOGS_DIR);
        fs::create_dir_all(&logs).unwrap();
        #[cfg(unix)]
        chmod(&logs, 0o555);
        let logger = logger_with_sizes(&logs, LevelFilter::Trace, tiny(3, 200));
        log_line(&logger, Level::Info, "semaphore_app", "still alive");
        let wrote = fs::metadata(logs.join("semaphore.log")).is_ok();
        #[cfg(unix)]
        chmod(&logs, 0o755);
        if wrote {
            // Running as root (or on a filesystem that ignores the mode): the fallback test
            // below still covers the failure path.
            return;
        }
        assert_eq!(logger.writing_files(), (false, false));
    }

    #[test]
    fn an_unwritable_directory_falls_back_to_the_console() {
        let dir = TempDir::new();
        // `logs` is a file, so the directory can't be created: deterministic, unlike a mode.
        fs::write(dir.0.join(LOGS_DIR), b"not a directory").unwrap();
        let logger = logger_with_sizes(&dir.0.join(LOGS_DIR), LevelFilter::Trace, tiny(3, 200));
        log_line(&logger, Level::Error, "semaphore_app", "write me anyway");
        assert_eq!(logger.writing_files(), (false, false));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_disk_turns_the_file_off_without_panicking() {
        let dir = TempDir::new();
        let echo = noop();
        let full = OpenOptions::new().write(true).open("/dev/full").unwrap();
        let mut file = RotatingFile {
            dir: dir.0.clone(),
            stem: APP_LOG,
            keep: 3,
            cap: 200,
            file: Some(full),
            len: 0,
        };
        file.write_line("no room", &echo);
        assert!(file.file.is_none(), "a failed write disables the family");
        file.write_line("still no panic", &echo);
    }

    #[test]
    fn voice_info_reaches_voice_log_at_the_warn_default() {
        let dir = TempDir::new();
        let logger = logger_with_sizes(&dir.0, LevelFilter::Warn, tiny(3, 800));
        log_line(&logger, Level::Info, "semaphore_app", "app info stays out");
        log_line(
            &logger,
            Level::Info,
            VOICE_TARGET,
            "encoder backend Media Foundation: listed",
        );
        let app = fs::read_to_string(dir.0.join("semaphore.log")).unwrap_or_default();
        let voice = fs::read_to_string(dir.0.join("voice.log")).unwrap();
        assert!(!app.contains("app info stays out"), "{app}");
        assert!(
            voice.contains("INFO  voice: encoder backend Media Foundation: listed"),
            "{voice}"
        );
        // The macro gate must let it through too, not just this sink.
        assert_eq!(LevelFilter::Warn.max(LevelFilter::Info), LevelFilter::Info);
        assert_eq!(LevelFilter::Off.max(LevelFilter::Info), LevelFilter::Info);
        assert_eq!(
            LevelFilter::Debug.max(LevelFilter::Info),
            LevelFilter::Debug
        );
    }

    #[test]
    fn voice_events_take_their_own_file() {
        let dir = TempDir::new();
        let logger = logger_with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 400));
        log_line(&logger, Level::Info, "semaphore_app", "an app line");
        log_line(&logger, Level::Info, VOICE_TARGET, "join target=channel");
        let app = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        let voice = fs::read_to_string(dir.0.join("voice.log")).unwrap();
        assert!(app.contains("an app line"));
        assert!(!app.contains("join target"), "{app}");
        assert!(voice.contains("voice: join target=channel"), "{voice}");
        assert!(!voice.contains("an app line"));
    }

    #[test]
    fn seeded_secrets_never_reach_a_file() {
        let dir = TempDir::new();
        let logger = logger_with_sizes(&dir.0, LevelFilter::Trace, tiny(5, 4096));
        let secrets = [
            "at-secret-9f3c",
            "rt-secret-77aa",
            "pw-hunter2",
            "invite-code-abc123",
        ];
        let lines = [
            (
                "semaphore_net::http",
                "GET https://chat.example.org/api/x?access_token=at-secret-9f3c&refresh_token=rt-secret-77aa failed",
            ),
            (
                "semaphore_net::http",
                "login refused LoginRequest { password: \"pw-hunter2\" }",
            ),
            (
                "semaphore_app::links",
                "opened semaphore://join/invite-code-abc123",
            ),
            (
                VOICE_TARGET,
                "join-failed target=channel error_class=media_unreachable message=\"wss://lk.example.org/rtc?access_token=at-secret-9f3c\"",
            ),
            (
                "semaphore_net::http",
                "Authorization: Bearer at-secret-9f3c (expired)",
            ),
        ];
        for (target, line) in lines {
            log_line(&logger, Level::Warn, target, line);
        }
        let mut written = String::new();
        for entry in fs::read_dir(&dir.0).unwrap() {
            let entry = entry.unwrap();
            if entry.path().extension().is_some_and(|ext| ext == "log") {
                written.push_str(&fs::read_to_string(entry.path()).unwrap());
            }
        }
        assert!(written.contains("<redacted>"), "nothing was redacted");
        for secret in secrets {
            assert!(
                !written.contains(secret),
                "{secret} was written:\n{written}"
            );
        }
    }

    #[test]
    fn an_address_after_a_newline_is_redacted() {
        let dir = TempDir::new();
        let logger = logger_with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 4096));
        log_line(
            &logger,
            Level::Error,
            "semaphore_app",
            "error:\n1.2.3.4 refused",
        );
        log_line(
            &logger,
            Level::Error,
            "semaphore_app",
            "lines\nfe80::1 down",
        );
        let app = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert!(app.contains("error:\\n<addr> refused"), "{app}");
        assert!(app.contains("lines\\n<addr> down"), "{app}");
        assert!(!app.contains("1.2.3.4"), "{app}");
        assert!(!app.contains("fe80"), "{app}");
    }

    #[test]
    fn voice_lines_lose_their_network_addresses() {
        let dir = TempDir::new();
        let logger = logger_with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 4096));
        log_line(
            &logger,
            Level::Warn,
            VOICE_TARGET,
            "libwebrtc: Candidate has an unknown component: \
             Cand[1:udp:16843009:1.2.3.x:5000:typ srflx raddr 0.0.0.0 rport 0]",
        );
        let voice = fs::read_to_string(dir.0.join("voice.log")).unwrap();
        assert!(voice.contains("<addr>:<port>"), "{voice}");
        assert!(voice.contains("typ srflx"), "{voice}");
        assert!(!voice.contains("1.2.3.x"), "{voice}");
        assert!(!voice.contains("0.0.0.0"), "{voice}");
        assert!(!voice.contains(":5000"), "{voice}");
    }

    #[test]
    fn libwebrtc_lines_lose_their_network_addresses_too() {
        let dir = TempDir::new();
        let logger = logger_with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 4096));
        log_line(
            &logger,
            Level::Warn,
            "libwebrtc",
            "Candidate has an unknown component: \
             Cand[1:udp:16843009:203.0.113.x:5000:typ srflx raddr [2001:db8::1]:9 rport 0]",
        );
        let app = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert!(app.contains("typ srflx"), "{app}");
        assert!(!app.contains("203.0.113"), "{app}");
        assert!(!app.contains("2001:db8"), "{app}");
        assert!(!app.contains(":5000"), "{app}");
    }

    #[test]
    fn a_failed_rename_keeps_the_current_file_and_appends() {
        let dir = TempDir::new();
        // `semaphore.1.log` is a directory with something in it: renaming the current file onto
        // it fails, as a file another process holds open does on Windows.
        fs::create_dir_all(dir.0.join("semaphore.1.log/held")).unwrap();
        let echo = noop();
        let mut file = RotatingFile::open(&dir.0, APP_LOG, 2, 20, &echo);
        file.write_line("012345678", &echo);
        file.write_line("abcdefghi", &echo);
        file.write_line("klmnopqrs", &echo);
        let current = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert_eq!(
            current, "012345678\nabcdefghi\nklmnopqrs\n",
            "nothing was lost"
        );
        assert!(file.file.is_some(), "still writing");
    }

    #[test]
    fn files_wait_until_attached() {
        let dir = TempDir::new();
        let logger = Logger::new(noop(), dir.0.clone(), LevelFilter::Trace, false, None);
        log_line(&logger, Level::Info, "semaphore_app", "before the lock");
        assert!(!dir.0.join("semaphore.log").exists(), "console only");
        logger.attach_with_sizes(&dir.0, tiny(3, 400));
        log_line(&logger, Level::Info, "semaphore_app", "after the lock");
        let text = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert!(!text.contains("before the lock"), "{text}");
        assert!(text.contains("after the lock"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn the_logs_folder_and_files_are_private() {
        let dir = TempDir::new();
        let logs = dir.0.join("data/logs");
        // A file left world-readable by an older build is made private too.
        fs::create_dir_all(&logs).unwrap();
        chmod(&logs, 0o755);
        fs::write(logs.join("voice.log"), "old\n").unwrap();
        chmod(&logs.join("voice.log"), 0o644);
        let logger = logger_with_sizes(&logs, LevelFilter::Trace, tiny(3, 400));
        log_line(&logger, Level::Info, "semaphore_app", "a line");
        assert_eq!(mode(&logs), 0o700);
        assert_eq!(mode(&logs.join("semaphore.log")), 0o600);
        assert_eq!(mode(&logs.join("voice.log")), 0o600);
        // A fresh folder is created private, with rotated files private too.
        let fresh = dir.0.join("fresh/logs");
        let echo = noop();
        let mut file = RotatingFile::open(&fresh, APP_LOG, 3, 20, &echo);
        file.write_line("012345678", &echo);
        file.write_line("abcdefghi", &echo);
        file.write_line("klmnopqrs", &echo);
        assert_eq!(mode(&fresh), 0o700);
        assert_eq!(mode(&fresh.join("semaphore.log")), 0o600);
        assert_eq!(mode(&fresh.join("semaphore.1.log")), 0o600);
    }

    #[test]
    fn dependency_debug_lines_stay_out_of_the_files_unless_asked() {
        let dir = TempDir::new();
        let logger = logger_with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 4096));
        log_line(&logger, Level::Debug, "hyper::client", "dependency debug");
        log_line(&logger, Level::Info, "hyper::client", "dependency info");
        log_line(&logger, Level::Debug, "semaphore_net::http", "our debug");
        log_line(&logger, Level::Trace, VOICE_TARGET, "voice trace");
        let app = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert!(!app.contains("dependency debug"), "{app}");
        assert!(app.contains("dependency info"), "{app}");
        assert!(app.contains("our debug"), "{app}");
        let voice = fs::read_to_string(dir.0.join("voice.log")).unwrap();
        assert!(voice.contains("voice trace"), "{voice}");
        let all = TempDir::new();
        let logger = Logger::new(noop(), all.0.clone(), LevelFilter::Trace, true, None);
        logger.attach_with_sizes(&all.0, tiny(3, 4096));
        log_line(&logger, Level::Debug, "hyper::client", "dependency debug");
        let app = fs::read_to_string(all.0.join("semaphore.log")).unwrap();
        assert!(app.contains("dependency debug"), "{app}");
    }

    // ---- Debug logging. ----

    #[test]
    fn debug_mode_lasts_twenty_four_hours_and_toggles_off() {
        let dir = TempDir::new();
        let logs = dir.0.join(LOGS_DIR);
        let before = unix_seconds(SystemTime::now());
        let expiry = set_debug(&logs, true).unwrap().expect("an expiry when on");
        let after = unix_seconds(SystemTime::now());
        let file = logs.join(DEBUG_FILE);
        assert!(file.is_file());
        #[cfg(unix)]
        {
            assert_eq!(mode(&logs), 0o700);
            assert_eq!(mode(&file), 0o600);
        }
        assert!(expiry >= UNIX_EPOCH + Duration::from_secs(before + 86_400));
        assert!(expiry <= UNIX_EPOCH + Duration::from_secs(after + 86_400));
        assert_eq!(debug_until(&logs), Some(expiry));

        // Toggling on twice rewrites the file for a fresh 24 hours.
        let again = set_debug(&logs, true).unwrap().expect("still on");
        assert!(again >= expiry);
        assert_eq!(debug_until(&logs), Some(again));

        assert_eq!(set_debug(&logs, false).unwrap(), None);
        assert!(!file.exists());
        assert_eq!(debug_until(&logs), None);
        assert_eq!(set_debug(&logs, false).unwrap(), None, "off twice is fine");
    }

    #[test]
    fn an_expired_debug_file_is_removed() {
        let dir = TempDir::new();
        let file = dir.0.join(DEBUG_FILE);
        fs::write(&file, "100\n").unwrap();
        assert_eq!(
            debug_until_at(&dir.0, UNIX_EPOCH + Duration::from_secs(101)),
            None
        );
        assert!(!file.exists());
    }

    #[test]
    fn the_clock_at_expiry_is_already_expired() {
        let dir = TempDir::new();
        let file = dir.0.join(DEBUG_FILE);
        fs::write(&file, "1000").unwrap();
        let expiry = UNIX_EPOCH + Duration::from_secs(1000);
        assert_eq!(
            debug_until_at(&dir.0, UNIX_EPOCH + Duration::from_secs(999)),
            Some(expiry)
        );
        assert!(file.exists());
        assert_eq!(debug_until_at(&dir.0, expiry), None);
        assert!(!file.exists());
    }

    #[test]
    fn an_expiry_beyond_one_debug_period_reads_as_off() {
        let dir = TempDir::new();
        let file = dir.0.join(DEBUG_FILE);
        let now = UNIX_EPOCH + Duration::from_secs(1000);
        let furthest = 1000 + DEBUG_DURATION.as_secs();
        fs::write(&file, furthest.to_string()).unwrap();
        assert_eq!(
            debug_until_at(&dir.0, now),
            Some(UNIX_EPOCH + Duration::from_secs(furthest))
        );
        fs::write(&file, (furthest + 1).to_string()).unwrap();
        assert_eq!(debug_until_at(&dir.0, now), None, "a clock that was ahead");
        assert!(!file.exists(), "the file goes");
    }

    #[test]
    fn garbage_in_the_debug_file_reads_as_off() {
        let dir = TempDir::new();
        let file = dir.0.join(DEBUG_FILE);
        for garbage in ["", "soon", "-5", "123abc", "999999999999999999999999"] {
            fs::write(&file, garbage).unwrap();
            assert_eq!(debug_until(&dir.0), None, "{garbage:?}");
        }
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert_eq!(debug_until(&dir.0), None, "a directory is unreadable");
    }

    #[test]
    fn debug_mode_raises_the_level_at_once_and_keeps_dependencies_out() {
        let dir = TempDir::new();
        let console: Arc<CaptureEcho> = Arc::default();
        let echo: Arc<dyn Echo> = console.clone();
        let logger = Logger::new(echo, dir.0.clone(), LevelFilter::Warn, false, None);
        logger.attach_with_sizes(&dir.0, tiny(3, 4096));

        log_line(&logger, Level::Info, "semaphore_app", "info before");
        log_line(&logger, Level::Debug, "semaphore_app", "debug before");

        logger.set_debug(true).unwrap();
        assert_eq!(logger.effective_level(), LevelFilter::Debug);
        log_line(&logger, Level::Info, "semaphore_app", "info during");
        log_line(&logger, Level::Debug, "semaphore_app", "debug during");
        log_line(
            &logger,
            Level::Debug,
            "hyper::client",
            "dependency debug during",
        );

        let file = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert!(file.contains("info during"), "{file}");
        assert!(file.contains("debug during"), "{file}");
        assert!(!file.contains("info before"), "{file}");
        assert!(!file.contains("debug before"), "{file}");
        assert!(
            !file.contains("dependency debug during"),
            "debug mode doesn't change the dependency rule: {file}"
        );
        let console = console.0.lock().unwrap().join("\n");
        assert!(
            console.contains("DEBUG semaphore_app: debug during"),
            "{console}"
        );
        assert!(
            !console.contains("dependency debug during"),
            "debug mode keeps dependencies' debug lines off the console too: {console}"
        );

        logger.set_debug(false).unwrap();
        assert_eq!(logger.effective_level(), LevelFilter::Warn);
        log_line(&logger, Level::Debug, "semaphore_app", "debug after");
        log_line(&logger, Level::Info, "semaphore_app", "info after");
        let file = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert!(!file.contains("debug after"), "{file}");
        assert!(!file.contains("info after"), "{file}");
        assert!(!dir.0.join(DEBUG_FILE).exists());
    }

    #[test]
    fn debug_mode_with_dependencies_lets_their_debug_lines_through() {
        let dir = TempDir::new();
        let until = SystemTime::now() + Duration::from_secs(3600);
        let logger = Logger::new(noop(), dir.0.clone(), LevelFilter::Info, true, Some(until));
        let dependency = Metadata::builder()
            .level(Level::Debug)
            .target("hyper::proto")
            .build();
        assert!(logger.enabled_at(&dependency, SystemTime::now()));
        let base_debug = Logger::new(noop(), dir.0.clone(), LevelFilter::Debug, false, None);
        assert!(
            base_debug.enabled_at(&dependency, SystemTime::now()),
            "SEMAPHORE_LOG=debug keeps every target, as before"
        );
    }

    #[test]
    fn debug_lines_stop_when_the_stored_expiry_passes() {
        let dir = TempDir::new();
        let expiry_secs = 1_000_000;
        fs::write(dir.0.join(DEBUG_FILE), "1").unwrap();
        let logger = Logger::new(noop(), dir.0.clone(), LevelFilter::Warn, false, None);
        logger.debug_until.store(expiry_secs, Ordering::Release);
        logger
            .level
            .store(filter_rank(LevelFilter::Debug), Ordering::Release);
        logger.attach_with_sizes(&dir.0, tiny(3, 4096));

        let debug = Metadata::builder()
            .level(Level::Debug)
            .target("semaphore_app")
            .build();
        let trace = Metadata::builder()
            .level(Level::Trace)
            .target("semaphore_app")
            .build();
        let just_before = UNIX_EPOCH + Duration::from_secs(expiry_secs - 1);
        let at_expiry = UNIX_EPOCH + Duration::from_secs(expiry_secs);
        let dependency = Metadata::builder()
            .level(Level::Debug)
            .target("hyper::proto")
            .build();
        assert!(logger.enabled_at(&debug, just_before));
        assert!(
            !logger.enabled_at(&dependency, just_before),
            "debug mode leaves dependencies at info"
        );
        assert!(!logger.enabled_at(&trace, just_before), "trace stays off");
        assert!(!logger.enabled_at(&debug, at_expiry));
        assert_eq!(logger.effective_level(), LevelFilter::Warn);
        assert!(!dir.0.join(DEBUG_FILE).exists(), "expired file removed");
    }

    #[test]
    fn toggling_debug_at_runtime_updates_the_installed_logger() {
        const CHILD: &str = "SEMAPHORE_LOGFILES_TEST_RUNTIME_DEBUG";
        if let Some(logs) = std::env::var_os(CHILD) {
            let dir = PathBuf::from(logs);
            static LOGGER: OnceLock<Logger> = OnceLock::new();
            let logger = LOGGER
                .get_or_init(|| Logger::new(noop(), dir.clone(), LevelFilter::Warn, false, None));
            logger.attach(&dir);
            assert!(install(logger), "install the process logger");
            log::debug!("before debug mode");
            set_debug(&dir, true).unwrap().expect("an expiry");
            assert_eq!(logger.effective_level(), LevelFilter::Debug);
            log::debug!("during debug mode");
            assert_eq!(set_debug(&dir, false).unwrap(), None);
            assert_eq!(logger.effective_level(), LevelFilter::Warn);
            log::debug!("after debug mode");
            return;
        }

        let dir = TempDir::new();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "tests::toggling_debug_at_runtime_updates_the_installed_logger",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, &dir.0)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "the child failed: {status}");
        let text = fs::read_to_string(dir.0.join("semaphore.log")).unwrap_or_default();
        assert!(text.contains("during debug mode"), "{text}");
        assert!(!text.contains("before debug mode"), "{text}");
        assert!(!text.contains("after debug mode"), "{text}");
    }

    // ---- Retention. ----

    #[test]
    fn attach_prunes_old_archives_and_crash_reports_but_keeps_the_current_file() {
        let dir = TempDir::new();
        let logs = dir.0.clone();
        let fresh_age = MAX_AGE - Duration::from_secs(3600);
        let old_age = MAX_AGE + Duration::from_secs(3600);
        for (name, age) in [
            ("semaphore.log", old_age),
            ("semaphore.1.log", fresh_age),
            ("semaphore.2.log", old_age),
            ("voice.log", old_age),
            ("voice.1.log", fresh_age),
            ("voice.2.log", old_age),
            ("crash-20200101-000000-000-1.txt", old_age),
            ("crash-20200102-000000-000-1.txt", old_age),
        ] {
            let path = logs.join(name);
            fs::write(&path, name).unwrap();
            set_age(&path, age);
        }
        let logger = Logger::new(noop(), logs.clone(), LevelFilter::Trace, false, None);
        logger.attach(&logs);
        assert!(logs.join("semaphore.log").exists(), "current app log stays");
        assert!(
            logs.join("semaphore.1.log").exists(),
            "an archive just under 14 days stays"
        );
        assert!(
            !logs.join("semaphore.2.log").exists(),
            "an archive over 14 days goes"
        );
        assert!(logs.join("voice.log").exists(), "current voice log stays");
        assert!(logs.join("voice.1.log").exists());
        assert!(!logs.join("voice.2.log").exists());
        assert!(!logs.join("crash-20200101-000000-000-1.txt").exists());
        assert!(
            logs.join("crash-20200102-000000-000-1.txt").exists(),
            "the newest crash report stays regardless of age"
        );
    }

    #[test]
    fn a_fresh_crash_report_does_not_protect_old_ones() {
        let dir = TempDir::new();
        let logs = dir.0.clone();
        let fresh = logs.join("crash-20300101-000000-000-1.txt");
        let old = logs.join("crash-20200101-000000-000-1.txt");
        fs::write(&fresh, "fresh").unwrap();
        fs::write(&old, "old").unwrap();
        set_age(&old, MAX_AGE + Duration::from_secs(3600));
        let logger = Logger::new(noop(), logs.clone(), LevelFilter::Trace, false, None);
        logger.attach(&logs);
        assert!(fresh.exists());
        assert!(!old.exists(), "an old report that isn't newest is deleted");
    }

    #[test]
    fn rotation_deletes_archives_past_the_age_limit() {
        let dir = TempDir::new();
        let logs = dir.0.clone();
        let echo = noop();
        let old = logs.join("semaphore.3.log");
        fs::write(&old, "old").unwrap();
        set_age(&old, MAX_AGE + Duration::from_secs(3600));
        let mut file = RotatingFile::open(&logs, APP_LOG, 5, 20, &echo);
        file.write_line("012345678", &echo);
        file.write_line("abcdefghi", &echo);
        file.write_line("klmnopqrs", &echo);
        // The old .3 shifted to .4 during rotation, then the age limit deleted it.
        assert!(!logs.join("semaphore.4.log").exists());
        assert!(logs.join("semaphore.1.log").exists());
    }

    // ---- Export. ----

    #[test]
    fn export_names_carry_the_utc_time() {
        assert_eq!(
            export_file_name(UNIX_EPOCH),
            "semaphore-logs-19700101-000000.zip"
        );
        let leap = UNIX_EPOCH + Duration::from_millis(1_709_210_096_789);
        assert_eq!(export_file_name(leap), "semaphore-logs-20240229-123456.zip");
    }

    #[test]
    fn export_zip_holds_logs_crash_reports_and_about_but_not_debug_until() {
        let dir = TempDir::new();
        let logs = dir.0.join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("semaphore.log"), "app\n").unwrap();
        fs::write(logs.join("semaphore.1.log"), "old app\n").unwrap();
        fs::write(logs.join("voice.log"), "voice\n").unwrap();
        fs::write(logs.join("crash-20260101-000000-000-1.txt"), "crash\n").unwrap();
        fs::write(logs.join(DEBUG_FILE), "9999999999").unwrap();
        fs::write(logs.join("notes.txt"), "not a log").unwrap();
        let dest = dir.0.join("out.zip");
        export_zip(&logs, &dest, "about text\n").unwrap();
        let entries = zip_entries(&dest);
        let names: BTreeSet<&str> = entries.iter().map(|(name, _, _)| name.as_str()).collect();
        assert_eq!(
            names,
            BTreeSet::from([
                "about.txt",
                "crash-20260101-000000-000-1.txt",
                "semaphore.1.log",
                "semaphore.log",
                "voice.log",
            ])
        );
        let about = entries
            .iter()
            .find(|(name, _, _)| name == "about.txt")
            .unwrap();
        assert_eq!(about.1, b"about text\n");
        assert!(!names.contains(DEBUG_FILE));
        assert!(!names.contains("notes.txt"));
        for (name, _, compression) in &entries {
            assert_eq!(*compression, CompressionMethod::Deflated, "{name}");
        }
        #[cfg(unix)]
        assert_eq!(mode(&dest), 0o600);
    }

    #[test]
    fn an_empty_folder_exports_a_zip_with_only_about() {
        let dir = TempDir::new();
        let logs = dir.0.join("logs");
        fs::create_dir_all(&logs).unwrap();
        let dest = dir.0.join("empty.zip");
        export_zip(&logs, &dest, "nothing to see\n").unwrap();
        let entries = zip_entries(&dest);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, "about.txt");
        assert_eq!(entries[0].1, b"nothing to see\n");
    }

    #[test]
    fn a_missing_folder_still_exports_about() {
        let dir = TempDir::new();
        let logs = dir.0.join("missing");
        let dest = dir.0.join("logs.zip");
        export_zip(&logs, &dest, "about\n").unwrap();
        let entries = zip_entries(&dest);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, "about.txt");
    }

    #[test]
    fn a_failed_export_leaves_no_file_or_temporary_behind() {
        let dir = TempDir::new();
        let logs = dir.0.join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("semaphore.log"), "line\n").unwrap();

        // The destination's parent is a regular file: creating the temp fails.
        let blocked = dir.0.join("blocked");
        fs::write(&blocked, b"not a directory").unwrap();
        let dest = blocked.join("logs.zip");
        assert!(export_zip(&logs, &dest, "about").is_err());
        assert!(!dest.exists());

        // The destination is an existing directory: the rename fails and the temp is removed.
        let dest_dir = dir.0.join("existing-dir");
        fs::create_dir_all(&dest_dir).unwrap();
        assert!(export_zip(&logs, &dest_dir, "about").is_err());
        assert!(dest_dir.is_dir());
        let leftovers: Vec<String> = fs::read_dir(&dir.0)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn a_file_rotated_away_during_an_export_is_skipped() {
        let dir = TempDir::new();
        let out = TempDir::new();
        fs::write(dir.0.join("semaphore.log"), "kept\n").unwrap();
        let listed = vec!["semaphore.4.log".to_owned(), "semaphore.log".to_owned()];
        let dest = out.0.join("logs.zip");
        export_listed(&dir.0, &listed, &dest, "about").unwrap();
        let entries = zip_entries(&dest);
        let names: Vec<&str> = entries.iter().map(|(name, ..)| name.as_str()).collect();
        assert_eq!(names, ["about.txt", "semaphore.log"]);
        assert_eq!(entries[1].1, b"kept\n");
    }

    #[test]
    fn secrets_never_reach_an_export() {
        let dir = TempDir::new();
        let logs = dir.0.join("logs");
        let logger = Logger::new(noop(), logs.clone(), LevelFilter::Trace, false, None);
        logger.attach(&logs);
        let secrets = [
            "at-secret-9f3c",
            "rt-secret-77aa",
            "pw-hunter2",
            "invite-code-abc123",
        ];
        let lines = [
            (
                "semaphore_net::http",
                "GET https://chat.example.org/api/x?access_token=at-secret-9f3c&refresh_token=rt-secret-77aa failed",
            ),
            (
                "semaphore_net::http",
                "login refused LoginRequest { password: \"pw-hunter2\" }",
            ),
            (
                "semaphore_app::links",
                "opened semaphore://join/invite-code-abc123",
            ),
            (
                VOICE_TARGET,
                "join-failed target=channel error_class=media_unreachable message=\"wss://lk.example.org/rtc?access_token=at-secret-9f3c\"",
            ),
        ];
        for (target, line) in lines {
            log_line(&logger, Level::Warn, target, line);
        }
        let dest = dir.0.join("logs.zip");
        export_zip(&logs, &dest, "about\n").unwrap();
        let entries = zip_entries(&dest);
        let all: String = entries
            .iter()
            .map(|(_, bytes, _)| String::from_utf8_lossy(bytes).into_owned())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(all.contains("<redacted>"), "nothing was redacted:\n{all}");
        for secret in secrets {
            assert!(!all.contains(secret), "{secret} reached the export");
        }
    }

    fn tiny(keep: usize, cap: u64) -> Sizes {
        Sizes {
            app: (keep, cap),
            voice: (keep, cap),
        }
    }
}
