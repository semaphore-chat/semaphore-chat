//! The app's logs: stderr as before, plus rotating files under `<data dir>/logs`.
//!
//! - `SEMAPHORE_LOG` picks the level (error, warn, info, debug, trace), as it always has. A
//!   packaged build (`SEMAPHORE_PACKAGED=1`) defaults to info; a development build to warn.
//! - `semaphore.log` and `voice.log` are size-capped and rotated by hand: five app files of 2 MiB
//!   and three voice files of 512 KiB. `.1` is the previous file, `.2` the one before it.
//! - A directory that can't be written (read-only, a full disk, no permission) turns the files off
//!   and says so on stderr once: start-up carries on, because a log is a diagnostic, not a feature.
//! - Every line is one line, with a UTC timestamp, and goes through [`semaphore_core::redact`]:
//!   tokens, passwords, invite codes and URL query strings never reach the file. Message text is
//!   never logged anywhere to begin with.
//! - Every line, on stderr and in both files, is also passed through [`redact_addresses`]:
//!   network addresses are redacted from every target before the line is written.
//! - The logs folder is private to the user (0700) and its files 0600, on Unix.
//! - Files start only once this process is the app ([`attach_files`] after the single-instance
//!   lock): a launch that hands a link to the running app logs to stderr only.
//! - With `SEMAPHORE_LOG=debug` or `trace`, the files keep dependencies' lines at info and above;
//!   `SEMAPHORE_LOG_DEPENDENCIES=1` keeps all of them. stderr always gets everything enabled.
//! - Voice events (`target: "voice"`) are the native counterpart of Electron's `voiceLog.ts`;
//!   they go to `voice.log` and to stderr, and not to `semaphore.log`.

use log::{LevelFilter, Log, Metadata, Record};
use std::borrow::Cow;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// Where the logs go for a given data directory.
pub fn logs_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(LOGS_DIR)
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
    level_for(std::env::var("SEMAPHORE_LOG").ok().as_deref())
}

fn level_for(asked: Option<&str>) -> LevelFilter {
    asked
        .and_then(|level| level.parse().ok())
        .unwrap_or_else(default_level)
}

/// The variable that keeps every dependency's debug and trace lines in the files too.
pub const LOG_DEPENDENCIES_VAR: &str = "SEMAPHORE_LOG_DEPENDENCIES";

/// The installed sink, so the files can be attached once this process knows it is the app.
static SINK: OnceLock<Sink> = OnceLock::new();

/// Installs the logger, writing to stderr only. `SEMAPHORE_LOG` stays as it was: stderr gets the
/// same lines in the same format. The files join with [`attach_files`], once this process holds
/// the single-instance lock: a second launch that only hands its link over must not write into,
/// or rotate, the running app's files.
pub fn init() -> LevelFilter {
    let level = level_from_env();
    let dependencies = std::env::var(LOG_DEPENDENCIES_VAR).is_ok_and(|value| value == "1");
    let sink = SINK.get_or_init(|| Sink::stderr_only(level, dependencies));
    if log::set_logger(sink).is_ok() {
        // Info must pass the macro gate even at the warn default or with
        // SEMAPHORE_LOG=off: `Sink::enabled` keeps only the voice target's
        // info lines then, and everything else still follows `level`.
        log::set_max_level(level.max(LevelFilter::Info));
    }
    level
}

/// Starts writing the files under `<data_dir>/logs`, when the directory allows it. Once only.
pub fn attach_files(data_dir: &Path) {
    if let Some(sink) = SINK.get() {
        sink.attach(&logs_dir(data_dir), DEFAULT_SIZES);
    }
}

/// One line on stderr. Never panics: `eprintln!` does on a closed stderr (EPIPE), and a logger
/// must not take the app down.
pub fn stderr_line(line: std::fmt::Arguments<'_>) {
    let mut stderr = std::io::stderr().lock();
    let _ = stderr.write_fmt(line);
    let _ = stderr.write_all(b"\n");
}

/// The stderr and file sink.
struct Sink {
    level: LevelFilter,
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

impl Sink {
    fn stderr_only(level: LevelFilter, dependencies: bool) -> Self {
        Self {
            level,
            dependencies,
            files: OnceLock::new(),
        }
    }

    #[cfg(test)]
    fn with_sizes(dir: &Path, level: LevelFilter, sizes: Sizes) -> Self {
        let sink = Self::stderr_only(level, false);
        sink.attach(dir, sizes);
        sink
    }

    fn attach(&self, dir: &Path, sizes: Sizes) {
        self.files.get_or_init(|| Files {
            app: Mutex::new(RotatingFile::open(dir, APP_LOG, sizes.app.0, sizes.app.1)),
            voice: Mutex::new(RotatingFile::open(
                dir,
                VOICE_LOG,
                sizes.voice.0,
                sizes.voice.1,
            )),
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
        let target = record.target();
        let ours =
            target == VOICE_TARGET || target.starts_with("semaphore") || target.starts_with("rig_");
        ours || self.dependencies || record.level() <= log::Level::Info
    }
}

impl Log for Sink {
    fn enabled(&self, metadata: &Metadata) -> bool {
        // Voice events are always written, at info and above, whatever
        // SEMAPHORE_LOG says: a packaged build's defaults must not hide the
        // one log that explains a call.
        metadata.level() <= self.level
            || (metadata.target() == VOICE_TARGET && metadata.level() <= log::Level::Info)
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        // stderr keeps the format it had before there were files.
        let redacted = semaphore_core::redact::redact(&record.args().to_string());
        // Addresses are redacted before the line breaks are escaped: a literal `n` before an
        // address would otherwise hide it. Every target: libwebrtc's own lines (target
        // `libwebrtc…`) print ICE candidates.
        let message = one_line(&redact_addresses(&redacted));
        stderr_line(format_args!(
            "{} {}: {}",
            record.level(),
            record.target(),
            message
        ));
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
            .write_line(&line);
    }

    fn flush(&self) {}
}

/// Creates the logs folder (and its parents) private to this user: logs and crash reports say
/// which servers and channels were used. An existing folder is made private too.
pub(crate) fn create_private_dir(dir: &Path) -> std::io::Result<()> {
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
pub(crate) fn private_file_options() -> OpenOptions {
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

/// What replaces a network address, and an address with its port.
const ADDRESS: &str = "<addr>";
const ADDRESS_PORT: &str = "<addr>:<port>";

/// Redacts network addresses from `text`. An address written with a port keeps the pair's shape,
/// `<addr>:<port>`; everything else on the line, such as candidate types and protocols, stays.
fn redact_addresses(text: &str) -> Cow<'_, str> {
    if !text.contains(['.', ':']) {
        return Cow::Borrowed(text);
    }
    let mut out: Option<String> = None;
    let mut copied = 0;
    let mut at = 0;
    while at < text.len() {
        let Some((end, replacement)) = address_at(text, at) else {
            at += 1;
            continue;
        };
        let out = out.get_or_insert_with(|| String::with_capacity(text.len()));
        out.push_str(&text[copied..at]);
        out.push_str(replacement);
        copied = end;
        at = end;
    }
    match out {
        None => Cow::Borrowed(text),
        Some(mut out) => {
            out.push_str(&text[copied..]);
            Cow::Owned(out)
        }
    }
}

/// The address (and port) starting at `at`, if one does.
fn address_at(text: &str, at: usize) -> Option<(usize, &'static str)> {
    let bytes = text.as_bytes();
    if let Some(previous) = at.checked_sub(1).map(|index| bytes[index])
        && (previous.is_ascii_alphanumeric() || matches!(previous, b'.' | b'_' | b'-'))
    {
        return None;
    }
    if bytes[at] == b'[' {
        let end = bracket_ipv6_end(bytes, at)?;
        return Some(with_port(bytes, end));
    }
    if let Some(end) = ipv4_end(bytes, at) {
        return Some(with_port(bytes, end));
    }
    if let Some(end) = ipv6_end(bytes, at) {
        return Some(with_port(bytes, end));
    }
    host_port_end(bytes, at).map(|end| (end, ADDRESS_PORT))
}

/// `<addr>` or `<addr>:<port>`, depending on whether a port follows `end`.
fn with_port(bytes: &[u8], end: usize) -> (usize, &'static str) {
    match port_end(bytes, end) {
        Some(end) => (end, ADDRESS_PORT),
        None => (end, ADDRESS),
    }
}

/// The index just past `[<ipv6>]` starting at `at`.
fn bracket_ipv6_end(bytes: &[u8], at: usize) -> Option<usize> {
    let close = at
        + 1
        + bytes[at + 1..]
            .iter()
            .take(64)
            .position(|byte| *byte == b']')?;
    (ipv6_end(bytes, at + 1)? == close).then_some(close + 1)
}

/// The index just past an IPv4 address starting at `at`. A masked octet is a run of `x`, `X`
/// or `*`, of any length (`1.2.3.xxx`).
fn ipv4_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut index = at;
    for octet in 0..4 {
        if octet > 0 {
            if bytes.get(index) != Some(&b'.') {
                return None;
            }
            index += 1;
        }
        match *bytes.get(index)? {
            b'x' | b'X' | b'*' => {
                while bytes
                    .get(index)
                    .is_some_and(|byte| matches!(byte, b'x' | b'X' | b'*'))
                {
                    index += 1;
                }
            }
            byte if byte.is_ascii_digit() => {
                let start = index;
                let mut value = 0u32;
                while let Some(byte) = bytes.get(index).filter(|byte| byte.is_ascii_digit()) {
                    if index - start >= 3 {
                        return None;
                    }
                    value = value * 10 + u32::from(*byte - b'0');
                    index += 1;
                }
                if value > 255 {
                    return None;
                }
            }
            _ => return None,
        }
    }
    if continues_number(bytes, index) {
        return None;
    }
    Some(index)
}

/// Whether `byte` starts or continues an IPv6 group: a hex digit, or a mask letter.
fn is_group_byte(byte: u8) -> bool {
    byte.is_ascii_hexdigit() || matches!(byte, b'x' | b'X')
}

/// The index just past an IPv6 address starting at `at`, full or `::`-compressed, with an optional
/// dotted-quad tail. A group may be masked with `x`/`X`, as libwebrtc prints it.
fn ipv6_end(bytes: &[u8], at: usize) -> Option<usize> {
    // Two groups immediately to the left mean this start is inside a longer colon-hex run (a
    // DTLS fingerprint, say): redact the run or nothing, never its tail.
    if at >= 2 && bytes[at - 1] == b':' {
        let mut group = at - 1;
        while group > 0 && is_group_byte(bytes[group - 1]) {
            group -= 1;
        }
        if group < at - 1
            && group >= 2
            && bytes[group - 1] == b':'
            && is_group_byte(bytes[group - 2])
        {
            return None;
        }
    }
    let mut index = at;
    let mut groups = 0usize;
    let mut compressed = false;
    if bytes.get(index) == Some(&b':') {
        if bytes.get(index + 1) != Some(&b':') {
            return None;
        }
        compressed = true;
        index += 2;
        if index == bytes.len() {
            return Some(index);
        }
    }
    loop {
        if let Some(end) = ipv4_end(bytes, index)
            && bytes.get(end) != Some(&b':')
        {
            groups += 2;
            index = end;
            break;
        }
        index = ipv6_group_end(bytes, index)?;
        groups += 1;
        if bytes.get(index) != Some(&b':') {
            break;
        }
        if bytes.get(index + 1) == Some(&b':') {
            if compressed {
                return None;
            }
            compressed = true;
            index += 2;
            if index == bytes.len() {
                break;
            }
            // `2001:db8::` is the whole address when a non-group byte follows.
            if !is_group_byte(bytes[index]) {
                break;
            }
        } else {
            // Eight groups and then `:<port>`: the port follows the address rather than being a
            // ninth group.
            if !compressed
                && groups == 8
                && let Some(port) = port_end(bytes, index)
            {
                // A colon-hex run after the port means those eight groups were the tail of a
                // longer run: leave the whole run alone.
                if bytes.get(port) == Some(&b':')
                    && bytes.get(port + 1).is_some_and(|byte| is_group_byte(*byte))
                {
                    return None;
                }
                return Some(index);
            }
            index += 1;
            if index == bytes.len() {
                return None;
            }
        }
        if groups > 8 {
            return None;
        }
    }
    if compressed {
        if groups >= 8 {
            return None;
        }
    } else if groups != 8 {
        return None;
    }
    if bytes
        .get(index)
        .is_some_and(|byte| byte.is_ascii_alphanumeric())
    {
        return None;
    }
    if bytes.get(index) == Some(&b'.')
        && bytes
            .get(index + 1)
            .is_some_and(|next| next.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(index)
}

/// The index just past one IPv6 group starting at `at`: one to four hex digits, or a masking
/// run of `x`/`X`.
fn ipv6_group_end(bytes: &[u8], at: usize) -> Option<usize> {
    match bytes.get(at)? {
        b'x' | b'X' => {
            let mut index = at + 1;
            while bytes
                .get(index)
                .is_some_and(|byte| matches!(byte, b'x' | b'X'))
            {
                index += 1;
            }
            Some(index)
        }
        _ => hex_group_end(bytes, at),
    }
}

/// The index just past one to four hex digits starting at `at`.
fn hex_group_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut index = at;
    while index < bytes.len() && bytes[index].is_ascii_hexdigit() {
        index += 1;
        if index - at > 4 {
            return None;
        }
    }
    (index > at).then_some(index)
}

/// Source-file extensions: `connection.cc:1234` is a location, not a host and its port.
const SOURCE_EXTENSIONS: &[&str] = &[
    "cc", "h", "hh", "hpp", "cpp", "cxx", "c", "mm", "m", "rs", "java", "kt", "go", "py", "js",
    "ts", "swift",
];

/// Whether `label` is a source-file extension.
fn is_source_extension(label: &[u8]) -> bool {
    SOURCE_EXTENSIONS
        .iter()
        .any(|extension| extension.as_bytes().eq_ignore_ascii_case(label))
}

/// The index just past a host name and its port starting at `at`.
fn host_port_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut index = at;
    while index < bytes.len()
        && (bytes[index].is_ascii_alphanumeric() || matches!(bytes[index], b'.' | b'-'))
    {
        index += 1;
        if index - at > 253 {
            return None;
        }
    }
    let host = &bytes[at..index];
    if !host.iter().any(|byte| byte.is_ascii_alphabetic()) {
        return None;
    }
    if !host.contains(&b'.') && !host.eq_ignore_ascii_case(b"localhost") {
        return None;
    }
    if is_source_extension(host.rsplit(|byte| *byte == b'.').next().unwrap_or_default()) {
        return None;
    }
    port_end(bytes, index)
}

/// The index just past `:<port>` starting at `at`, if a port is there.
fn port_end(bytes: &[u8], at: usize) -> Option<usize> {
    if bytes.get(at) != Some(&b':') {
        return None;
    }
    let mut index = at + 1;
    let start = index;
    let mut value = 0u32;
    while let Some(byte) = bytes.get(index).filter(|byte| byte.is_ascii_digit()) {
        if index - start >= 5 {
            return None;
        }
        value = value * 10 + u32::from(*byte - b'0');
        index += 1;
    }
    if index == start || value == 0 || value > 65535 || continues_number(bytes, index) {
        return None;
    }
    Some(index)
}

/// Whether the bytes at `end` continue a number or an address (`1.2.3.4.5`, `1.2.3.4:80.5`).
fn continues_number(bytes: &[u8], end: usize) -> bool {
    match bytes.get(end) {
        Some(byte) if byte.is_ascii_alphanumeric() => true,
        Some(b'.') => bytes
            .get(end + 1)
            .is_some_and(|next| next.is_ascii_alphanumeric()),
        _ => false,
    }
}

impl RotatingFile {
    /// Opens (or rotates) the current file. A failure is reported on stderr and leaves the family
    /// off: the app runs without file logging.
    fn open(dir: &Path, stem: &'static str, keep: usize, cap: u64) -> Self {
        let mut file = Self {
            dir: dir.to_path_buf(),
            stem,
            keep: keep.max(1),
            cap: cap.max(1),
            file: None,
            len: 0,
        };
        if let Err(error) = create_private_dir(dir) {
            stderr_line(format_args!(
                "semaphore-app: not writing the {stem} log: {error}; logging to stderr only"
            ));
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
                    file.rotate();
                }
                file
            }
            Err(error) => {
                stderr_line(format_args!(
                    "semaphore-app: not writing the {} log at {}: {error}; logging to stderr only",
                    file.stem,
                    file.current().display()
                ));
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
    fn write_line(&mut self, line: &str) {
        if self.file.is_none() {
            return;
        }
        let bytes = line.len() as u64 + 1;
        if self.len > 0 && self.len + bytes > self.cap {
            self.rotate();
        }
        let Some(handle) = &mut self.file else {
            return;
        };
        if let Err(error) = handle
            .write_all(line.as_bytes())
            .and_then(|()| handle.write_all(b"\n"))
        {
            stderr_line(format_args!(
                "semaphore-app: writing the {} log failed: {error}; logging to stderr only",
                self.stem
            ));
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
    fn rotate(&mut self) {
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
                stderr_line(format_args!(
                    "semaphore-app: rotating the {} log failed: {error}; appending to it",
                    self.stem
                ));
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
                stderr_line(format_args!(
                    "semaphore-app: rotating the {} log failed: {error}; logging to stderr only",
                    self.stem
                ));
            }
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
    use log::{Level, Record};
    use std::fs;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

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

    #[cfg(unix)]
    fn chmod(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    /// Writes one record through the sink, as the installed logger would.
    fn log_line(sink: &Sink, level: Level, target: &str, message: &str) {
        let text = message.to_owned();
        sink.log(
            &Record::builder()
                .args(format_args!("{text}"))
                .level(level)
                .target(target)
                .build(),
        );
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

    #[test]
    fn timestamps_are_utc_and_exact() {
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        // 2024-02-29T12:34:56.789Z (a leap day).
        let leap = UNIX_EPOCH + std::time::Duration::from_millis(1_709_210_096_789);
        assert_eq!(timestamp(leap), "2024-02-29T12:34:56.789Z");
    }

    #[test]
    fn the_level_comes_from_the_variable_and_falls_back() {
        assert_eq!(level_for(Some("debug")), LevelFilter::Debug);
        assert_eq!(level_for(Some("trace")), LevelFilter::Trace);
        assert_eq!(level_for(Some("off")), LevelFilter::Off);
        assert_eq!(level_for(Some("loud")), default_level());
        assert_eq!(level_for(None), default_level());
    }

    #[test]
    fn a_line_goes_to_stderr_and_the_current_file() {
        let dir = TempDir::new();
        let sink = Sink::with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 200));
        log_line(&sink, Level::Info, "semaphore_app", "hello from the test");
        assert!(sink.writing_files().0);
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
        let sink = Sink::with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 120));
        // Each line is longer than a third of the cap, so every second or third line rotates.
        for index in 0..12 {
            log_line(
                &sink,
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
        // Nine characters plus the newline is ten bytes: two fill a 20-byte cap exactly, and the
        // third write rotates before it lands.
        let mut file = RotatingFile::open(&dir.0, APP_LOG, 3, 20);
        file.write_line("012345678");
        file.write_line("abcdefghi");
        assert_eq!(file.len, 20, "the second line fit exactly");
        file.write_line("klmnopqrs");
        let current = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        let previous = fs::read_to_string(dir.0.join("semaphore.1.log")).unwrap();
        assert_eq!(current, "klmnopqrs\n");
        assert_eq!(previous, "012345678\nabcdefghi\n");
    }

    #[test]
    fn concurrent_writers_never_split_a_line() {
        let dir = TempDir::new();
        let sink = Arc::new(Sink::with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 160)));
        let mut threads = Vec::new();
        for thread in 0..4 {
            let sink = sink.clone();
            threads.push(std::thread::spawn(move || {
                for line in 0..40 {
                    log_line(
                        &sink,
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
        let mut seen = std::collections::BTreeSet::new();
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
        let sink = Sink::with_sizes(&logs, LevelFilter::Trace, tiny(3, 200));
        log_line(&sink, Level::Info, "semaphore_app", "still alive");
        let wrote = fs::metadata(logs.join("semaphore.log")).is_ok();
        #[cfg(unix)]
        chmod(&logs, 0o755);
        if wrote {
            // Running as root (or on a filesystem that ignores the mode): the fallback test
            // below still covers the failure path.
            return;
        }
        assert_eq!(sink.writing_files(), (false, false));
    }

    #[test]
    fn an_unwritable_directory_falls_back_to_stderr() {
        let dir = TempDir::new();
        // `logs` is a file, so the directory can't be created: deterministic, unlike a mode.
        fs::write(dir.0.join(LOGS_DIR), b"not a directory").unwrap();
        let sink = Sink::with_sizes(&dir.0.join(LOGS_DIR), LevelFilter::Trace, tiny(3, 200));
        log_line(&sink, Level::Error, "semaphore_app", "write me anyway");
        assert_eq!(sink.writing_files(), (false, false));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_disk_turns_the_file_off_without_panicking() {
        let dir = TempDir::new();
        let full = OpenOptions::new().write(true).open("/dev/full").unwrap();
        let mut file = RotatingFile {
            dir: dir.0.clone(),
            stem: APP_LOG,
            keep: 3,
            cap: 200,
            file: Some(full),
            len: 0,
        };
        file.write_line("no room");
        assert!(file.file.is_none(), "a failed write disables the family");
        file.write_line("still no panic");
    }

    #[test]
    fn voice_info_reaches_voice_log_at_the_warn_default() {
        let dir = TempDir::new();
        let sink = Sink::with_sizes(&dir.0, LevelFilter::Warn, tiny(3, 800));
        log_line(&sink, Level::Info, "semaphore_app", "app info stays out");
        log_line(
            &sink,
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
        let sink = Sink::with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 400));
        log_line(&sink, Level::Info, "semaphore_app", "an app line");
        log_line(&sink, Level::Info, VOICE_TARGET, "join target=channel");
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
        let sink = Sink::with_sizes(&dir.0, LevelFilter::Trace, tiny(5, 4096));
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
            log_line(&sink, Level::Warn, target, line);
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
    fn ipv4_addresses_are_redacted() {
        assert_eq!(
            redact_addresses("peer 1.2.3.4 connected"),
            "peer <addr> connected"
        );
        assert_eq!(redact_addresses("1.2.3.4:7880"), "<addr>:<port>");
        assert_eq!(redact_addresses("192.168.0.10:51000"), "<addr>:<port>");
        assert_eq!(
            redact_addresses("srflx 1.2.3.x:5000"),
            "srflx <addr>:<port>"
        );
        assert_eq!(redact_addresses("masked 1.2.3.*"), "masked <addr>");
        assert_eq!(redact_addresses("10.x.0.255"), "<addr>");
        assert_eq!(redact_addresses("255.255.255.255"), "<addr>");
        // A sentence's full stop after the port is not part of it.
        assert_eq!(redact_addresses("to 1.2.3.4:7880."), "to <addr>:<port>.");
        // A mask may be any number of characters.
        assert_eq!(redact_addresses("1.2.3.xxx"), "<addr>");
        assert_eq!(redact_addresses("1.2.3.**"), "<addr>");
        assert_eq!(redact_addresses("10.0.x.*"), "<addr>");
        // Three parts is a version, an octet over 255 isn't an address, five parts is neither.
        assert_eq!(redact_addresses("1.2.3"), "1.2.3");
        assert_eq!(redact_addresses("1.2.3.456"), "1.2.3.456");
        assert_eq!(redact_addresses("1.2.3.4.5"), "1.2.3.4.5");
    }

    #[test]
    fn ipv6_addresses_are_redacted() {
        assert_eq!(redact_addresses("2001:db8:0:0:0:0:0:1"), "<addr>");
        assert_eq!(redact_addresses("2001:db8::1"), "<addr>");
        assert_eq!(redact_addresses("::1"), "<addr>");
        assert_eq!(redact_addresses("::"), "<addr>");
        assert_eq!(redact_addresses("fe80::1%eth0"), "<addr>%eth0");
        assert_eq!(redact_addresses("[2001:db8::1]:7880"), "<addr>:<port>");
        assert_eq!(redact_addresses("[::1]:7880"), "<addr>:<port>");
        assert_eq!(redact_addresses("mapped ::ffff:192.0.2.1"), "mapped <addr>");
        // libwebrtc masks the last five groups of an IPv6 address: `x` stands for a group.
        assert_eq!(redact_addresses("2001:db8:1:x:x:x:x:x"), "<addr>");
        assert_eq!(redact_addresses("2001:DB8:1:X:X:X:X:X"), "<addr>");
        assert_eq!(
            redact_addresses("Cand[1:udp:16843009:2001:db8:1:x:x:x:x:x:5000:typ host]"),
            "Cand[1:udp:16843009:<addr>:<port>:typ host]"
        );
        assert_eq!(
            redact_addresses("[2001:db8:1:x:x:x:x:x]:5000"),
            "<addr>:<port>"
        );
        // A compressed address may end at `::`.
        assert_eq!(redact_addresses("2001:db8::"), "<addr>");
        assert_eq!(redact_addresses("from 2001:db8:: on"), "from <addr> on");
        assert_eq!(redact_addresses("[2001:db8::]:5000"), "<addr>:<port>");
        // Six colon-separated pairs are a MAC address, and two groups are not an address.
        assert_eq!(redact_addresses("aa:bb:cc:dd:ee:ff"), "aa:bb:cc:dd:ee:ff");
        assert_eq!(redact_addresses("dead:beef"), "dead:beef");
    }

    #[test]
    fn a_dtls_fingerprint_is_left_whole() {
        // Thirty-two groups: no IPv6 address has more than eight, and no tail of it may pass as
        // one, whether the last groups are letters or digits.
        let fingerprints = [
            "a=fingerprint:sha-256 \
             AB:CD:EF:01:23:45:67:89:12:34:56:78:9A:BC:DE:F0:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00",
            "a=fingerprint:sha-256 \
             AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67:89",
        ];
        for fingerprint in fingerprints {
            assert_eq!(redact_addresses(fingerprint), fingerprint);
        }
    }

    #[test]
    fn hosts_with_ports_are_redacted() {
        assert_eq!(redact_addresses("lk.example.org:7880"), "<addr>:<port>");
        assert_eq!(
            redact_addresses("https://chat.example.org:8443/api"),
            "https://<addr>:<port>/api"
        );
        assert_eq!(redact_addresses("localhost:3000"), "<addr>:<port>");
        assert_eq!(redact_addresses("turn.example.org:3478"), "<addr>:<port>");
        assert_eq!(redact_addresses("abc123.local:5000"), "<addr>:<port>");
    }

    #[test]
    fn source_locations_are_not_hosts_and_ports() {
        // libwebrtc starts each line with `(file.cc:line): `, and Rust panics carry
        // `file.rs:line:column`.
        for text in [
            "(connection.cc:1234): Conn[1]",
            "(port.cc:421): Port created",
            "(channel.h:88): configured",
            "src/main.rs:42:5",
            "p2p/base/port.cc:900",
            "panicked at crates/semaphore-app/src/main.rs:42:5",
        ] {
            assert_eq!(redact_addresses(text), text, "{text}");
            assert!(
                matches!(redact_addresses(text), Cow::Borrowed(_)),
                "{text} was copied"
            );
        }
    }

    #[test]
    fn an_address_after_a_newline_is_redacted() {
        let dir = TempDir::new();
        let sink = Sink::with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 4096));
        log_line(
            &sink,
            Level::Error,
            "semaphore_app",
            "error:\n1.2.3.4 refused",
        );
        log_line(&sink, Level::Error, "semaphore_app", "lines\nfe80::1 down");
        let app = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert!(app.contains("error:\\n<addr> refused"), "{app}");
        assert!(app.contains("lines\\n<addr> down"), "{app}");
        assert!(!app.contains("1.2.3.4"), "{app}");
        assert!(!app.contains("fe80"), "{app}");
    }

    #[test]
    fn an_ice_candidate_keeps_its_types_and_protocols() {
        let line = "Candidate has an unknown component: \
                    Cand[1:udp:16843009:1.2.3.x:5000:typ srflx raddr 0.0.0.0 rport 0]";
        assert_eq!(
            redact_addresses(line),
            "Candidate has an unknown component: \
             Cand[1:udp:16843009:<addr>:<port>:typ srflx raddr <addr> rport 0]"
        );
    }

    #[test]
    fn every_address_on_a_line_is_redacted() {
        assert_eq!(
            redact_addresses("from 10.0.0.5:1000 to [2001:db8::2]:2000, relay 1.2.3.*"),
            "from <addr>:<port> to <addr>:<port>, relay <addr>"
        );
        assert_eq!(
            redact_addresses("Cand[1:udp:1:1.2.3.x:5000:typ host] and 2001:db8::1"),
            "Cand[1:udp:1:<addr>:<port>:typ host] and <addr>"
        );
    }

    #[test]
    fn things_that_are_not_addresses_stay_whole() {
        for text in [
            "version 1.2.3",
            "v1.2.3.4",
            "2026-12-11T12:34:56.789Z",
            "0xdeadbeef",
            "1080p",
            "3440x1440",
            "16:9",
            "std::io::Error",
            "candidate types: host, srflx, relay, prflx",
            "codec VP8:1080",
            "nothing to see",
        ] {
            assert_eq!(redact_addresses(text), text, "{text}");
            assert!(
                matches!(redact_addresses(text), Cow::Borrowed(_)),
                "{text} was copied"
            );
        }
    }

    #[test]
    fn voice_lines_lose_their_network_addresses() {
        let dir = TempDir::new();
        let sink = Sink::with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 4096));
        log_line(
            &sink,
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
        let sink = Sink::with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 4096));
        log_line(
            &sink,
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
        let mut file = RotatingFile::open(&dir.0, APP_LOG, 2, 20);
        file.write_line("012345678");
        file.write_line("abcdefghi");
        file.write_line("klmnopqrs");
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
        let sink = Sink::stderr_only(LevelFilter::Trace, false);
        log_line(&sink, Level::Info, "semaphore_app", "before the lock");
        assert!(!dir.0.join("semaphore.log").exists(), "stderr only");
        sink.attach(&dir.0, tiny(3, 400));
        log_line(&sink, Level::Info, "semaphore_app", "after the lock");
        let text = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert!(!text.contains("before the lock"), "{text}");
        assert!(text.contains("after the lock"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn the_logs_folder_and_files_are_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = TempDir::new();
        let logs = dir.0.join("data/logs");
        // A file left world-readable by an older build is made private too.
        fs::create_dir_all(&logs).unwrap();
        chmod(&logs, 0o755);
        fs::write(logs.join("voice.log"), "old\n").unwrap();
        chmod(&logs.join("voice.log"), 0o644);
        let sink = Sink::with_sizes(&logs, LevelFilter::Trace, tiny(3, 400));
        log_line(&sink, Level::Info, "semaphore_app", "a line");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&logs), 0o700);
        assert_eq!(mode(&logs.join("semaphore.log")), 0o600);
        assert_eq!(mode(&logs.join("voice.log")), 0o600);
        // A fresh folder is created private, with rotated files private too.
        let fresh = dir.0.join("fresh/logs");
        let mut file = RotatingFile::open(&fresh, APP_LOG, 3, 20);
        file.write_line("012345678");
        file.write_line("abcdefghi");
        file.write_line("klmnopqrs");
        assert_eq!(mode(&fresh), 0o700);
        assert_eq!(mode(&fresh.join("semaphore.log")), 0o600);
        assert_eq!(mode(&fresh.join("semaphore.1.log")), 0o600);
    }

    #[test]
    fn dependency_debug_lines_stay_out_of_the_files_unless_asked() {
        let dir = TempDir::new();
        let sink = Sink::with_sizes(&dir.0, LevelFilter::Trace, tiny(3, 4096));
        log_line(&sink, Level::Debug, "hyper::client", "dependency debug");
        log_line(&sink, Level::Info, "hyper::client", "dependency info");
        log_line(&sink, Level::Debug, "semaphore_net::http", "our debug");
        log_line(&sink, Level::Trace, VOICE_TARGET, "voice trace");
        let app = fs::read_to_string(dir.0.join("semaphore.log")).unwrap();
        assert!(!app.contains("dependency debug"), "{app}");
        assert!(app.contains("dependency info"), "{app}");
        assert!(app.contains("our debug"), "{app}");
        let voice = fs::read_to_string(dir.0.join("voice.log")).unwrap();
        assert!(voice.contains("voice trace"), "{voice}");
        let all = TempDir::new();
        let sink = Sink::stderr_only(LevelFilter::Trace, true);
        sink.attach(&all.0, tiny(3, 4096));
        log_line(&sink, Level::Debug, "hyper::client", "dependency debug");
        let app = fs::read_to_string(all.0.join("semaphore.log")).unwrap();
        assert!(app.contains("dependency debug"), "{app}");
    }

    /// `eprintln!` panics when stderr is a closed pipe; the sink must not. Run in a child whose
    /// stderr is a pipe with no reader, so every write fails with EPIPE.
    #[cfg(unix)]
    #[test]
    fn a_closed_stderr_never_panics_the_logger() {
        const CHILD: &str = "SEMAPHORE_LOG_TEST_CLOSED_STDERR";
        if std::env::var_os(CHILD).is_some() {
            let sink = Sink::stderr_only(LevelFilter::Trace, false);
            log_line(&sink, Level::Error, "semaphore_app", "into a closed pipe");
            log_line(&sink, Level::Warn, "semaphore_app", "and again");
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

    fn tiny(keep: usize, cap: u64) -> Sizes {
        Sizes {
            app: (keep, cap),
            voice: (keep, cap),
        }
    }
}
