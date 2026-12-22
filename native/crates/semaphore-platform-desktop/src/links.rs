//! `semaphore://` links: finding them in a launch's arguments, and telling the OS that this app opens
//! them.
//!
//! Nothing here trusts a link. [`from_args`] only picks candidates by prefix and length; the app
//! parses each one with `semaphore_ui::nav::parse_deep_link` and drops what doesn't parse.
//!
//! - **Linux:** a desktop entry with `MimeType=x-scheme-handler/semaphore;` in the user's
//!   applications directory, and our entry as the scheme's default in the user's `mimeapps.list`,
//!   as Electron's `setAsDefaultProtocolClient` does through `xdg-settings`. When a package
//!   installed an entry with our id it owns the registration; the one thing written then is the
//!   default, taken back from Electron's entry ([`ELECTRON_DESKTOP_ID`]) if that holds it.
//! - **Windows:** `HKCU\Software\Classes\semaphore` with `URL Protocol` and an open command.

use semaphore_core::platform::CoreError;
use std::path::{Path, PathBuf};

/// The scheme, as the OS registers it.
pub const SCHEME: &str = "semaphore";

/// The desktop entry's id (its file name) and the Wayland app id, which must match for the
/// compositor to find the icon.
pub const APP_ID: &str = "app.semaphorechat.semaphore";

/// Electron's desktop entry: electron-builder's `linux.executableName`
/// (`frontend/electron-builder.yml`), which its `setAsDefaultProtocolClient` made the default.
pub const ELECTRON_DESKTOP_ID: &str = "semaphore-chat.desktop";

/// Longer is garbage: `deep-link-parser.ts` caps a link at this too.
pub const MAX_LINK_LENGTH: usize = 2048;

/// At most this many links from one launch.
pub const MAX_LINKS: usize = 8;

/// The arguments that look like `semaphore://` links, in order. A prefix check, not validation.
pub fn from_args<S: AsRef<str>>(args: &[S]) -> Vec<String> {
    args.iter()
        .map(AsRef::as_ref)
        .filter(|arg| is_candidate(arg))
        .take(MAX_LINKS)
        .map(str::to_owned)
        .collect()
}

/// Whether a string could be one of our links: our scheme (any case), `://`, and not too long.
pub fn is_candidate(arg: &str) -> bool {
    arg.len() <= MAX_LINK_LENGTH
        && arg
            .get(..SCHEME.len() + 3)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("semaphore://"))
}

/// What to register: the program a link starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterTarget {
    /// The executable; on Linux the AppImage itself when running from one (`$APPIMAGE`).
    pub exe: PathBuf,
    /// Linux: `$XDG_DATA_HOME` (`~/.local/share`).
    pub data_home: PathBuf,
    /// Linux: `$XDG_CONFIG_HOME` (`~/.config`).
    pub config_home: PathBuf,
    /// Linux: `$XDG_DATA_DIRS`, where packages install desktop entries.
    pub data_dirs: Vec<PathBuf>,
}

impl RegisterTarget {
    /// This process, with the XDG directories from the environment. `None` when there's no home
    /// directory or the executable can't be found.
    pub fn from_env() -> Option<Self> {
        let home = directories::BaseDirs::new()?;
        let exe = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::current_exe().ok())?;
        let data_dirs = std::env::var_os("XDG_DATA_DIRS")
            .filter(|dirs| !dirs.is_empty())
            .map(|dirs| std::env::split_paths(&dirs).collect())
            .unwrap_or_else(|| vec!["/usr/local/share".into(), "/usr/share".into()]);
        Some(Self {
            exe,
            data_home: home.data_dir().to_path_buf(),
            config_home: home.config_dir().to_path_buf(),
            data_dirs,
        })
    }
}

/// What a registration did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Registered {
    /// Written now, or already as it should be.
    Ours,
    /// A package installed an entry with our id; it owns the registration.
    Packaged(PathBuf),
    /// `mimeapps.list` is a symlink (home-manager, stow): another tool manages it, so nothing
    /// was written.
    ManagedElsewhere(PathBuf),
}

/// Registers the scheme for `target`, writing only what differs. Every start may call it.
pub fn register(target: &RegisterTarget) -> Result<Registered, CoreError> {
    #[cfg(windows)]
    return windows::register(target);
    #[cfg(not(windows))]
    return linux::register(target);
}

/// Who opens `semaphore://` links now, as far as this user's settings say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkStatus {
    /// Registered for this executable, as `register` would leave it.
    Ours,
    /// A package installed an entry with our id; it owns the registration.
    Packaged(PathBuf),
    /// Another program is the default handler: its desktop id (Linux) or open command (Windows).
    Another(String),
    /// Nothing handles the scheme.
    NotRegistered,
    /// `mimeapps.list` is a symlink (home-manager, stow): another tool manages it, and this app
    /// won't replace it.
    ManagedElsewhere(PathBuf),
}

/// Reads who opens `semaphore://` links for `target`, writing nothing.
pub fn status(target: &RegisterTarget) -> Result<LinkStatus, CoreError> {
    #[cfg(windows)]
    return windows::status(target);
    #[cfg(not(windows))]
    return linux::status(target);
}

/// What an unregistration did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unregistered {
    /// This app's registration is gone.
    Removed,
    /// A package installed it; only the package can remove it.
    Packaged(PathBuf),
    /// Another program owns the scheme, or nothing does: left alone.
    NotOurs,
    /// `mimeapps.list` is managed by another tool (a symlink): left alone.
    ManagedElsewhere(PathBuf),
}

/// Rewrites a registration this app wrote in an older form (Windows: an open command without
/// `--`; Linux: an `Exec` line without `--` before `%u`, or needlessly quoted) to the current one. True if it rewrote
/// something. Only a registration that is this executable's is touched; everywhere else, and
/// when it's current, nothing is written.
pub fn upgrade(target: &RegisterTarget) -> Result<bool, CoreError> {
    #[cfg(windows)]
    return windows::upgrade(target);
    #[cfg(target_os = "linux")]
    return linux::upgrade(target);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = target;
        Ok(false)
    }
}

/// Removes this app's registration, and only ever the parts this user can undo: no `sudo`, no
/// package files. Left alone when another program owns the scheme.
///
/// **Linux:** the `x-scheme-handler/semaphore` default in the user's `mimeapps.list` goes (when it
/// names our entry), then the entry itself, if it is the generated one, and the icon. Other
/// handler lists (`~/.config/<desktop>-mimeapps.list`, `[Added Associations]`, `/usr/share`) are
/// not ours to edit: a desktop environment that reads a per-desktop list may still offer the
/// scheme until it is told again.
///
/// **Windows:** `HKCU\Software\Classes\semaphore` is deleted, when its open command starts this
/// executable (the same test the installer's uninstaller makes).
pub fn unregister(target: &RegisterTarget) -> Result<Unregistered, CoreError> {
    #[cfg(windows)]
    return windows::unregister(target);
    #[cfg(not(windows))]
    return linux::unregister(target);
}

/// The default handler `mimeapps.list` names for `mime`, if any.
pub fn default_handler(mimeapps: &str, mime: &str) -> Option<String> {
    let mut in_defaults = false;
    for line in mimeapps.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_defaults = line == "[Default Applications]";
            continue;
        }
        if !in_defaults {
            continue;
        }
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == mime
        {
            return value
                .split(';')
                .next()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned);
        }
    }
    None
}

/// A marker in the desktop entry we write, so a later start knows the file is ours to replace.
pub const GENERATED_KEY: &str = "X-Semaphore-Generated";

/// One argument of a desktop entry's `Exec` key: bare when the spec asks for no quoting (xdg-utils
/// 1.2.1 can't resolve a quoted program), else as [`quoted_exec_arg`]. `None` for a path a desktop
/// entry can't carry (a control character, or not UTF-8).
pub fn exec_arg(path: &Path) -> Option<String> {
    // The spec's reserved characters, plus `%` (a field code unless doubled), `=` (not allowed in a
    // program's name) and any whitespace a reader might split on.
    const RESERVED: &str = "\"'\\><~|&;$*?#()`%=";
    let text = path.to_str()?;
    if text.chars().any(char::is_control) {
        return None;
    }
    if text
        .chars()
        .any(|c| c.is_whitespace() || RESERVED.contains(c))
    {
        return quoted_exec_arg(path);
    }
    Some(text.to_owned())
}

/// Quotes one argument of a desktop entry's `Exec` key: double quotes, with `"`, `` ` ``, `$` and
/// `\` escaped, and `%` doubled. The key's value is also a string, whose own escaping is undone
/// first, so every backslash of the quoting is doubled again (the spec's `\\\\` and `\\$`).
fn quoted_exec_arg(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    if text.chars().any(char::is_control) {
        return None;
    }
    let mut quoted = String::from("\"");
    for character in text.chars() {
        match character {
            // `\$`: the string escape leaves `\$`, the Exec quoting then `$`.
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(character);
            }
            // Escaped for the Exec quoting, then for the string value: four in the file.
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    Some(quoted)
}

/// The desktop entry for `exe`.
pub fn desktop_entry(exe: &Path) -> Option<String> {
    let exec = exec_arg(exe)?;
    Some(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Semaphore\n\
         Comment=Voice and text chat\n\
         Exec={exec} -- %u\n\
         Icon={APP_ID}\n\
         Terminal=false\n\
         Categories=Network;Chat;InstantMessaging;\n\
         MimeType=x-scheme-handler/{SCHEME};\n\
         StartupWMClass={APP_ID}\n\
         {GENERATED_KEY}=true\n"
    ))
}

/// `mimeapps.list` with `mime=desktop_id` as the default, everything else as it was. `None` when
/// it already says so.
pub fn with_default_handler(existing: &str, mime: &str, desktop_id: &str) -> Option<String> {
    const SECTION: &str = "[Default Applications]";
    let wanted = format!("{mime}={desktop_id}");
    let mut lines: Vec<String> = existing.lines().map(str::to_owned).collect();
    let section = lines.iter().position(|line| line.trim() == SECTION);
    match section {
        Some(start) => {
            let end = lines[start + 1..]
                .iter()
                .position(|line| line.trim_start().starts_with('['))
                .map_or(lines.len(), |offset| start + 1 + offset);
            let existing_key = (start + 1..end).find(|&index| {
                lines[index]
                    .split_once('=')
                    .is_some_and(|(key, _)| key.trim() == mime)
            });
            match existing_key {
                Some(index) if lines[index].trim() == wanted => return None,
                Some(index) => lines[index] = wanted,
                None => {
                    // After the section's last non-blank line.
                    let mut at = end;
                    while at > start + 1 && lines[at - 1].trim().is_empty() {
                        at -= 1;
                    }
                    lines.insert(at, wanted);
                }
            }
        }
        None => {
            if lines.last().is_some_and(|line| !line.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(SECTION.to_owned());
            lines.push(wanted);
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    Some(out)
}

/// `mimeapps.list` with its default for `mime` taken out, when that default is `desktop_id`:
/// every other line as it was. `None` when it names anything else, or nothing.
pub fn without_default_handler(existing: &str, mime: &str, desktop_id: &str) -> Option<String> {
    if default_handler(existing, mime).as_deref() != Some(desktop_id) {
        return None;
    }
    const SECTION: &str = "[Default Applications]";
    let mut lines: Vec<String> = existing.lines().map(str::to_owned).collect();
    let start = lines.iter().position(|line| line.trim() == SECTION)?;
    let end = lines[start + 1..]
        .iter()
        .position(|line| line.trim_start().starts_with('['))
        .map_or(lines.len(), |offset| start + 1 + offset);
    let key = (start + 1..end).find(|&index| {
        lines[index]
            .split_once('=')
            .is_some_and(|(key, _)| key.trim() == mime)
    })?;
    lines.remove(key);
    let mut out = lines.join("\n");
    out.push('\n');
    Some(out)
}

/// `mimeapps.list` with `from`, the first handler of its default for `mime`, replaced by `to`:
/// every other byte as it was. `None` when the default is anything else, or there is none.
pub fn replacing_default_handler(
    existing: &str,
    mime: &str,
    from: &str,
    to: &str,
) -> Option<String> {
    let mut in_defaults = false;
    let mut offset = 0;
    for raw in existing.split_inclusive('\n') {
        let start = offset;
        offset += raw.len();
        let line = raw.trim();
        if line.starts_with('[') {
            in_defaults = line == "[Default Applications]";
            continue;
        }
        if !in_defaults {
            continue;
        }
        let Some((key, value)) = raw.split_once('=') else {
            continue;
        };
        if key.trim() != mime {
            continue;
        }
        let first = value.split(';').next()?;
        if first.trim() != from {
            return None;
        }
        let at = start + key.len() + 1 + (first.len() - first.trim_start().len());
        let mut out = existing.to_owned();
        out.replace_range(at..at + from.len(), to);
        return Some(out);
    }
    None
}

/// Writes `contents` to `path` through a temp file in the same directory, unless it's already
/// there.
#[cfg(not(windows))]
fn write_if_changed(path: &Path, contents: &[u8]) -> std::io::Result<bool> {
    if std::fs::read(path).is_ok_and(|current| current == contents) {
        return Ok(false);
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("file"),
        std::process::id()
    ));
    std::fs::write(&temp, contents)?;
    // The file keeps its mode (a private mimeapps.list stays private).
    if let Ok(meta) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&temp, meta.permissions());
    }
    std::fs::rename(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })?;
    Ok(true)
}

fn failed(what: &str, error: impl std::fmt::Display) -> CoreError {
    CoreError::Failed {
        message: format!("cannot register semaphore:// links: {what}: {error}"),
    }
}

#[cfg(not(windows))]
mod linux {
    use super::*;

    use crate::icon::ICON_PNG;

    /// A package's desktop entry with our id, in `$XDG_DATA_DIRS`. `~/.local/share` in that list
    /// (some sessions add it) holds our own generated entry, which is not a package's.
    fn packaged_entry(target: &RegisterTarget) -> Option<PathBuf> {
        let file_name = format!("{APP_ID}.desktop");
        let ours = target.data_home.join("applications").join(&file_name);
        target
            .data_dirs
            .iter()
            .map(|dir| dir.join("applications").join(&file_name))
            .find(|path| {
                path.is_file()
                    && !(same_file(path, &ours)
                        && std::fs::read_to_string(path)
                            .is_ok_and(|text| text.contains(&format!("{GENERATED_KEY}=true"))))
            })
    }

    fn same_file(a: &Path, b: &Path) -> bool {
        match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }

    /// Whether the user's default for the scheme is Electron's entry.
    fn electron_holds(target: &RegisterTarget) -> bool {
        std::fs::read_to_string(target.config_home.join("mimeapps.list")).is_ok_and(|text| {
            default_handler(&text, &format!("x-scheme-handler/{SCHEME}")).as_deref()
                == Some(ELECTRON_DESKTOP_ID)
        })
    }

    /// Takes the default from Electron's entry, when it holds it: that one name in
    /// `mimeapps.list` changes. A symlinked list is written where it points (the link stays);
    /// a read-only one is left alone.
    fn take_from_electron(target: &RegisterTarget) -> Result<(), CoreError> {
        if !electron_holds(target) {
            return Ok(());
        }
        let error = |error: std::io::Error| failed("mimeapps.list", error);
        let path =
            std::fs::canonicalize(target.config_home.join("mimeapps.list")).map_err(error)?;
        if std::fs::metadata(&path)
            .map_err(error)?
            .permissions()
            .readonly()
        {
            return Err(failed("mimeapps.list", "it is read-only"));
        }
        let existing = std::fs::read_to_string(&path).map_err(error)?;
        if let Some(updated) = replacing_default_handler(
            &existing,
            &format!("x-scheme-handler/{SCHEME}"),
            ELECTRON_DESKTOP_ID,
            &format!("{APP_ID}.desktop"),
        ) {
            write_if_changed(&path, updated.as_bytes()).map_err(error)?;
        }
        Ok(())
    }

    /// `mimeapps.list`, when it is a symlink: another tool manages it.
    fn managed_mimeapps(target: &RegisterTarget) -> Option<PathBuf> {
        let path = target.config_home.join("mimeapps.list");
        std::fs::symlink_metadata(&path)
            .is_ok_and(|meta| meta.file_type().is_symlink())
            .then_some(path)
    }

    pub fn status(target: &RegisterTarget) -> Result<LinkStatus, CoreError> {
        let file_name = format!("{APP_ID}.desktop");
        if let Some(packaged) = packaged_entry(target) {
            // Electron still holding the default is the one case a start acts on.
            return Ok(if electron_holds(target) {
                LinkStatus::Another(ELECTRON_DESKTOP_ID.to_owned())
            } else {
                LinkStatus::Packaged(packaged)
            });
        }
        if let Some(managed) = managed_mimeapps(target) {
            return Ok(LinkStatus::ManagedElsewhere(managed));
        }
        let mimeapps = match std::fs::read_to_string(target.config_home.join("mimeapps.list")) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(failed("mimeapps.list", error)),
        };
        let Some(handler) = default_handler(&mimeapps, &format!("x-scheme-handler/{SCHEME}"))
        else {
            return Ok(LinkStatus::NotRegistered);
        };
        if handler != file_name {
            return Ok(LinkStatus::Another(handler));
        }
        // Our id is the default: ours if the entry starts this executable.
        let entry = std::fs::read_to_string(target.data_home.join("applications").join(&file_name))
            .unwrap_or_default();
        Ok(if exec_form(&entry, &target.exe).is_some() {
            LinkStatus::Ours
        } else {
            LinkStatus::Another(file_name)
        })
    }

    /// Whether a desktop entry's `Exec` line is ours for `exe`, and in which form: the current
    /// one (`exe -- %u`, quoted only if it must be) or one older builds wrote (always quoted,
    /// with or without the `--`), still ours.
    fn exec_form(entry: &str, exe: &Path) -> Option<CommandForm> {
        let exec = entry.lines().find_map(|line| line.strip_prefix("Exec="))?;
        let program = exec_arg(exe)?;
        if exec == format!("{program} -- %u") {
            return Some(CommandForm::Current);
        }
        let quoted = quoted_exec_arg(exe)?;
        [
            format!("{program} %u"),
            format!("{quoted} -- %u"),
            format!("{quoted} %u"),
        ]
        .iter()
        .any(|old| old == exec)
        .then_some(CommandForm::Legacy)
    }

    /// An entry this executable wrote in an old form (quoted when it needn't be, or no `--`
    /// before `%u`): written again in the current one.
    pub fn upgrade(target: &RegisterTarget) -> Result<bool, CoreError> {
        let file_name = format!("{APP_ID}.desktop");
        let entry = std::fs::read_to_string(target.data_home.join("applications").join(&file_name))
            .unwrap_or_default();
        // Only an entry we wrote is rewritten, so only that counts as upgraded.
        if !entry.contains(&format!("{GENERATED_KEY}=true"))
            || exec_form(&entry, &target.exe) != Some(CommandForm::Legacy)
            || status(target)? != LinkStatus::Ours
        {
            return Ok(false);
        }
        register(target)?;
        Ok(true)
    }

    /// Takes the default and our own files away; a package's entry (which `status` reports as
    /// `Packaged`) and anything the user wrote are left alone.
    pub fn unregister(target: &RegisterTarget) -> Result<Unregistered, CoreError> {
        let file_name = format!("{APP_ID}.desktop");
        match status(target)? {
            LinkStatus::Ours => {}
            LinkStatus::Packaged(entry) => return Ok(Unregistered::Packaged(entry)),
            LinkStatus::ManagedElsewhere(path) => return Ok(Unregistered::ManagedElsewhere(path)),
            LinkStatus::Another(_) | LinkStatus::NotRegistered => {
                return Ok(Unregistered::NotOurs);
            }
        }
        // The default first: between the two writes the entry may point at a file that's gone,
        // which no desktop environment minds, while the other order would leave it pointing here.
        let mimeapps = target.config_home.join("mimeapps.list");
        let existing = match std::fs::read_to_string(&mimeapps) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(failed("mimeapps.list", error)),
        };
        if let Some(updated) =
            without_default_handler(&existing, &format!("x-scheme-handler/{SCHEME}"), &file_name)
        {
            write_if_changed(&mimeapps, updated.as_bytes())
                .map_err(|error| failed("mimeapps.list", error))?;
        }
        // Only the entry we wrote is ours: one the user made with our id stays theirs.
        let entry_path = target.data_home.join("applications").join(&file_name);
        if std::fs::read_to_string(&entry_path)
            .is_ok_and(|text| text.contains(&format!("{GENERATED_KEY}=true")))
        {
            std::fs::remove_file(&entry_path)
                .map_err(|error| failed("the desktop entry", error))?;
        }
        let icon = target
            .data_home
            .join("icons/hicolor/512x512/apps")
            .join(format!("{APP_ID}.png"));
        if icon.is_file() {
            std::fs::remove_file(&icon).map_err(|error| failed("the icon", error))?;
        }
        Ok(Unregistered::Removed)
    }

    pub fn register(target: &RegisterTarget) -> Result<Registered, CoreError> {
        let file_name = format!("{APP_ID}.desktop");
        if let Some(packaged) = packaged_entry(target) {
            take_from_electron(target)?;
            return Ok(Registered::Packaged(packaged));
        }
        // A symlinked mimeapps.list is another tool's (home-manager, stow): writing through a temp
        // file would replace the link with a plain file. Nothing is written, the entry included.
        if let Some(managed) = managed_mimeapps(target) {
            return Ok(Registered::ManagedElsewhere(managed));
        }
        let entry_path = target.data_home.join("applications").join(&file_name);
        // A file with our id that we didn't write (the user's own, say) stays; it only loses the
        // default if it doesn't claim the scheme, which is then still ours to set.
        let foreign = std::fs::read_to_string(&entry_path)
            .is_ok_and(|text| !text.contains(&format!("{GENERATED_KEY}=true")));
        if !foreign {
            let entry = desktop_entry(&target.exe)
                .ok_or_else(|| failed("the executable's path", "not a valid desktop entry path"))?;
            write_if_changed(&entry_path, entry.as_bytes())
                .map_err(|error| failed("the desktop entry", error))?;
            let icon = target
                .data_home
                .join("icons/hicolor/512x512/apps")
                .join(format!("{APP_ID}.png"));
            write_if_changed(&icon, ICON_PNG).map_err(|error| failed("the icon", error))?;
        }
        let mimeapps = target.config_home.join("mimeapps.list");
        let existing = match std::fs::read_to_string(&mimeapps) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(failed("mimeapps.list", error)),
        };
        if let Some(updated) =
            with_default_handler(&existing, &format!("x-scheme-handler/{SCHEME}"), &file_name)
        {
            write_if_changed(&mimeapps, updated.as_bytes())
                .map_err(|error| failed("mimeapps.list", error))?;
        }
        Ok(Registered::Ours)
    }
}

/// The registry values for the scheme, as `(subkey of HKCU, value name or "" for the default,
/// data)`. Plain data, so it's tested anywhere.
pub fn registry_values(exe: &Path) -> Vec<(String, String, String)> {
    let base = format!(r"Software\Classes\{SCHEME}");
    let exe = exe.display();
    vec![
        (base.clone(), String::new(), "URL:Semaphore".into()),
        (base.clone(), "URL Protocol".into(), String::new()),
        (
            format!(r"{base}\DefaultIcon"),
            String::new(),
            format!("\"{exe}\",0"),
        ),
        (
            format!(r"{base}\shell\open\command"),
            String::new(),
            open_command(&exe.to_string()),
        ),
    ]
}

/// The scheme's open command for `exe`: `"exe" -- "%1"`. The `--` ends the app's options, so
/// whatever a link holds (a `"` that closes the quoting early, say) is never read as one.
pub fn open_command(exe: &str) -> String {
    format!("\"{exe}\" -- \"%1\"")
}

/// Which form of our open command a registered command is, for `exe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandForm {
    /// `"exe" -- "%1"`, as this build writes it.
    Current,
    /// `"exe" "%1"`, as builds before the `--` wrote it (and their installer): still ours, and
    /// rewritten on the next start.
    Legacy,
}

/// Whether `command` is our open command for `exe`, and in which form. Paths compare as Windows
/// compares them: without case, `/` as `\`, and without a `\\?\` prefix.
pub fn command_form(command: &str, exe: &Path) -> Option<CommandForm> {
    let rest = command.trim().strip_prefix('"')?;
    let (path, args) = rest.split_once('"')?;
    if !same_windows_path(path, &exe.to_string_lossy()) {
        return None;
    }
    match args.trim() {
        r#"-- "%1""# => Some(CommandForm::Current),
        r#""%1""# => Some(CommandForm::Legacy),
        _ => None,
    }
}

/// Two Windows paths that name the same file as the registry would see it.
pub fn same_windows_path(a: &str, b: &str) -> bool {
    fn normal(path: &str) -> String {
        let path = path.replace('/', "\\");
        let path = path
            .strip_prefix(r"\\?\UNC\")
            .map(|rest| format!(r"\\{rest}"))
            .or_else(|| path.strip_prefix(r"\\?\").map(str::to_owned))
            .unwrap_or(path);
        path.to_lowercase()
    }
    normal(a) == normal(b)
}

/// One `REG_SZ` value under `HKEY_CURRENT_USER\<subkey>`, as text. The updater reads the
/// installer's `InstallLocation` with it.
#[cfg(windows)]
pub(crate) fn registry_value(subkey: &str, name: &str) -> Option<String> {
    windows::value(subkey, name)
}

/// Sets one `REG_SZ` value under `HKEY_CURRENT_USER\<subkey>`, creating the key.
#[cfg(windows)]
pub(crate) fn set_registry_value(subkey: &str, name: &str, data: &str) -> Result<(), CoreError> {
    windows::set(subkey, name, data)
}

#[cfg(windows)]
mod windows {
    use super::*;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    fn read(key: HKEY, name: &[u16]) -> Option<Vec<u16>> {
        let mut size = 0u32;
        let mut kind = 0u32;
        // SAFETY: a size query with no buffer.
        let status = unsafe {
            RegQueryValueExW(
                key,
                name.as_ptr(),
                std::ptr::null(),
                &mut kind,
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if status != ERROR_SUCCESS || kind != REG_SZ {
            return None;
        }
        let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
        // SAFETY: `buffer` holds `size` bytes.
        let status = unsafe {
            RegQueryValueExW(
                key,
                name.as_ptr(),
                std::ptr::null(),
                &mut kind,
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        (status == ERROR_SUCCESS).then_some(buffer)
    }

    /// One value, as text.
    pub(super) fn value(subkey: &str, name: &str) -> Option<String> {
        let subkey_w = wide(subkey);
        let mut key: HKEY = std::ptr::null_mut();
        // SAFETY: a valid string, and `key` is closed below.
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                KEY_QUERY_VALUE,
                &mut key,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let text = read(key, &wide(name)).map(|data| {
            let end = data.iter().position(|&c| c == 0).unwrap_or(data.len());
            String::from_utf16_lossy(&data[..end])
        });
        // SAFETY: opened above.
        unsafe { RegCloseKey(key) };
        text
    }

    /// Ours when the open command starts this executable and every other value `register`
    /// writes is there too; another program's command names it.
    pub fn status(target: &RegisterTarget) -> Result<LinkStatus, CoreError> {
        let base = format!(r"Software\Classes\{SCHEME}");
        let command_key = format!(r"{base}\shell\open\command");
        let Some(command) = value(&command_key, "") else {
            return Ok(LinkStatus::NotRegistered);
        };
        if command_form(&command, &target.exe).is_none() {
            return Ok(LinkStatus::Another(command));
        }
        for (subkey, name, data) in registry_values(&target.exe) {
            if subkey == command_key {
                continue;
            }
            let found = value(&subkey, &name);
            let matches = match found.as_deref() {
                // The icon names the executable too: compared as a path, like the command.
                Some(found) if name.is_empty() && subkey.ends_with("DefaultIcon") => found
                    .strip_suffix(",0")
                    .and_then(|quoted| quoted.strip_prefix('"')?.strip_suffix('"'))
                    .is_some_and(|path| same_windows_path(path, &target.exe.to_string_lossy())),
                Some(found) => found == data,
                None => false,
            };
            if !matches {
                return Ok(LinkStatus::Another(format!("HKCU\\{subkey}")));
            }
        }
        Ok(LinkStatus::Ours)
    }

    /// An open command in the old form (`"exe" "%1"`) for this executable: written again in the
    /// current one.
    pub fn upgrade(target: &RegisterTarget) -> Result<bool, CoreError> {
        let command_key = format!(r"Software\Classes\{SCHEME}\shell\open\command");
        let legacy = value(&command_key, "").is_some_and(|command| {
            command_form(&command, &target.exe) == Some(CommandForm::Legacy)
        });
        if !legacy || status(target)? != LinkStatus::Ours {
            return Ok(false);
        }
        register(target)?;
        Ok(true)
    }

    /// Deletes the scheme's key, when it starts this executable. The installer's uninstaller makes
    /// the same test before it deletes the same key.
    pub fn unregister(target: &RegisterTarget) -> Result<Unregistered, CoreError> {
        match status(target)? {
            LinkStatus::Ours => {}
            LinkStatus::Another(command) => {
                log::info!("semaphore:// is registered by {command}; leaving it");
                return Ok(Unregistered::NotOurs);
            }
            LinkStatus::Packaged(entry) => return Ok(Unregistered::Packaged(entry)),
            LinkStatus::ManagedElsewhere(path) => return Ok(Unregistered::ManagedElsewhere(path)),
            LinkStatus::NotRegistered => return Ok(Unregistered::NotOurs),
        }
        let base = wide(&format!(r"Software\Classes\{SCHEME}"));
        // SAFETY: a valid string; the key is the one `status` just read.
        let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, base.as_ptr()) };
        if status != ERROR_SUCCESS {
            return Err(failed(
                "the scheme's registry key",
                format!("RegDeleteTreeW {status}"),
            ));
        }
        Ok(Unregistered::Removed)
    }

    pub fn register(target: &RegisterTarget) -> Result<Registered, CoreError> {
        for (subkey, name, data) in registry_values(&target.exe) {
            set(&subkey, &name, &data)?;
        }
        Ok(Registered::Ours)
    }

    /// One `REG_SZ` value under `HKEY_CURRENT_USER\<subkey>`, creating the key; a value that
    /// already holds `data` is left alone.
    pub(super) fn set(subkey: &str, name: &str, data: &str) -> Result<(), CoreError> {
        let subkey_w = wide(subkey);
        let mut key: HKEY = std::ptr::null_mut();
        // SAFETY: valid strings, and `key` is closed below.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_QUERY_VALUE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(failed(subkey, format!("RegCreateKeyExW {status}")));
        }
        let name_w = wide(name);
        let data_w = wide(data);
        let status = if read(key, &name_w).is_some_and(|current| {
            current
                .iter()
                .take_while(|&&c| c != 0)
                .eq(data_w.iter().take_while(|&&c| c != 0))
        }) {
            ERROR_SUCCESS
        } else {
            // SAFETY: `data_w` is `len * 2` bytes, NUL included.
            unsafe {
                RegSetValueExW(
                    key,
                    name_w.as_ptr(),
                    0,
                    REG_SZ,
                    data_w.as_ptr().cast(),
                    (data_w.len() * 2) as u32,
                )
            }
        };
        // SAFETY: opened above.
        unsafe { RegCloseKey(key) };
        if status != ERROR_SUCCESS {
            return Err(failed(subkey, format!("RegSetValueExW {status}")));
        }
        Ok(())
    }

    /// Windows only (the `windows-link` CI job): [`registry_value`] against a real, temporary
    /// HKCU key, as the updater reads the installer's `InstallLocation`.
    #[cfg(test)]
    mod windows_only_tests {
        use super::*;

        fn set(subkey: &str, name: &str, data: &str) {
            let subkey_w = wide(subkey);
            let mut key: HKEY = std::ptr::null_mut();
            // SAFETY: valid strings; `key` is closed below.
            let status = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    subkey_w.as_ptr(),
                    0,
                    std::ptr::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    std::ptr::null(),
                    &mut key,
                    std::ptr::null_mut(),
                )
            };
            assert_eq!(status, ERROR_SUCCESS);
            let name_w = wide(name);
            let data_w = wide(data);
            // SAFETY: `data_w` is `len * 2` bytes, NUL included.
            let status = unsafe {
                RegSetValueExW(
                    key,
                    name_w.as_ptr(),
                    0,
                    REG_SZ,
                    data_w.as_ptr().cast(),
                    (data_w.len() * 2) as u32,
                )
            };
            // SAFETY: opened above.
            unsafe { RegCloseKey(key) };
            assert_eq!(status, ERROR_SUCCESS);
        }

        #[test]
        fn windows_only_reads_a_value_from_a_temporary_hkcu_key() {
            let subkey = format!(r"Software\semaphore-test-registry-{}", std::process::id());
            set(
                &subkey,
                "InstallLocation",
                r"C:\Users\Someone\Programs\Semaphore Chat",
            );
            assert_eq!(
                crate::links::registry_value(&subkey, "InstallLocation").as_deref(),
                Some(r"C:\Users\Someone\Programs\Semaphore Chat")
            );
            assert_eq!(crate::links::registry_value(&subkey, "Missing"), None);
            assert_eq!(
                crate::links::registry_value(&format!(r"{subkey}\nope"), "InstallLocation"),
                None
            );
            let base = wide(&subkey);
            // SAFETY: a valid string; the key this test made.
            let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, base.as_ptr()) };
            assert_eq!(status, ERROR_SUCCESS);
            assert_eq!(
                crate::links::registry_value(&subkey, "InstallLocation"),
                None
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_handler_is_read_from_the_defaults_section_only() {
        let text = "[Added Associations]\nx-scheme-handler/semaphore=other.desktop;\n\n[Default Applications]\ntext/html=firefox.desktop\nx-scheme-handler/semaphore = app.semaphorechat.semaphore.desktop;old.desktop\n";
        assert_eq!(
            default_handler(text, "x-scheme-handler/semaphore").as_deref(),
            Some("app.semaphorechat.semaphore.desktop")
        );
        assert_eq!(default_handler(text, "x-scheme-handler/http"), None);
        assert_eq!(default_handler("", "x-scheme-handler/semaphore"), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn status_reads_what_register_writes_and_writes_nothing() {
        let dir =
            std::env::temp_dir().join(format!("semaphore-links-status-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let target = RegisterTarget {
            exe: dir.join("bin/semaphore-app"),
            data_home: dir.join("data"),
            config_home: dir.join("config"),
            data_dirs: vec![dir.join("system")],
        };
        assert_eq!(status(&target).unwrap(), LinkStatus::NotRegistered);
        assert!(!dir.exists(), "status wrote nothing");
        assert_eq!(register(&target).unwrap(), Registered::Ours);
        assert_eq!(status(&target).unwrap(), LinkStatus::Ours);
        // Another build registered under our id: not this executable's.
        let moved = RegisterTarget {
            exe: dir.join("elsewhere/semaphore-app"),
            ..target.clone()
        };
        assert_eq!(
            status(&moved).unwrap(),
            LinkStatus::Another(format!("{APP_ID}.desktop"))
        );
        // A package's entry owns it.
        let packaged = dir
            .join("system/applications")
            .join(format!("{APP_ID}.desktop"));
        std::fs::create_dir_all(packaged.parent().unwrap()).unwrap();
        std::fs::write(&packaged, "[Desktop Entry]\n").unwrap();
        assert_eq!(status(&target).unwrap(), LinkStatus::Packaged(packaged));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_our_scheme_is_picked_from_the_arguments() {
        let args = [
            "--server",
            "https://chat.example",
            "semaphore://community/x",
            "SEMAPHORE://join/abc",
            "semaphore:/missing-slash",
            "https://semaphore://nope",
            "semaphorex://community/x",
        ];
        assert_eq!(
            from_args(&args),
            vec!["semaphore://community/x", "SEMAPHORE://join/abc"]
        );
    }

    #[test]
    fn oversized_and_too_many_links_are_dropped() {
        let long = format!("semaphore://join/{}", "a".repeat(MAX_LINK_LENGTH));
        assert!(from_args(&[long]).is_empty());
        let many: Vec<String> = (0..20).map(|n| format!("semaphore://join/{n}")).collect();
        assert_eq!(from_args(&many).len(), MAX_LINKS);
        // Multi-byte text right at the prefix boundary doesn't panic.
        assert!(from_args(&["semaphoré://x", "é"]).is_empty());
    }

    #[test]
    fn exec_paths_are_quoted_and_escaped() {
        assert_eq!(
            exec_arg(Path::new("/opt/Semaphore Chat/semaphore")).as_deref(),
            Some("\"/opt/Semaphore Chat/semaphore\"")
        );
        assert_eq!(
            exec_arg(Path::new("/a/$b`c\"d%e")).as_deref(),
            Some("\"/a/\\\\$b\\\\`c\\\\\"d%%e\"")
        );
        assert_eq!(
            exec_arg(Path::new("/a\\b")).as_deref(),
            Some("\"/a\\\\\\\\b\"")
        );
        assert_eq!(exec_arg(Path::new("/a\nb")), None);
    }

    #[test]
    fn a_path_that_needs_no_quoting_is_written_bare() {
        assert_eq!(
            exec_arg(Path::new("/home/u/Apps/Semaphore-1.0.AppImage")).as_deref(),
            Some("/home/u/Apps/Semaphore-1.0.AppImage")
        );
        for path in [
            "/a b",
            "/a'b",
            "/a>b",
            "/a<b",
            "/a~b",
            "/a|b",
            "/a&b",
            "/a;b",
            "/a*b",
            "/a?b",
            "/a#b",
            "/a(b",
            "/a)b",
            "/a=b",
            "/a%b",
            "/a\u{a0}b",
        ] {
            assert!(
                exec_arg(Path::new(path)).unwrap().starts_with('"'),
                "{path}"
            );
        }
    }

    #[test]
    fn the_desktop_entry_claims_the_scheme() {
        let entry = desktop_entry(Path::new("/usr/bin/semaphore-app")).unwrap();
        assert!(
            entry.contains("Exec=/usr/bin/semaphore-app -- %u\n"),
            "{entry}"
        );
        assert!(
            entry.contains("MimeType=x-scheme-handler/semaphore;\n"),
            "{entry}"
        );
        assert!(
            entry.contains("StartupWMClass=app.semaphorechat.semaphore\n"),
            "{entry}"
        );
        assert!(entry.contains("X-Semaphore-Generated=true\n"), "{entry}");
    }

    const MIME: &str = "x-scheme-handler/semaphore";
    const ID: &str = "app.semaphorechat.semaphore.desktop";

    #[test]
    fn mimeapps_gains_a_section_when_it_has_none() {
        assert_eq!(
            with_default_handler("", MIME, ID).unwrap(),
            "[Default Applications]\nx-scheme-handler/semaphore=app.semaphorechat.semaphore.desktop\n"
        );
        assert_eq!(
            with_default_handler("[Added Associations]\ntext/plain=a.desktop;", MIME, ID).unwrap(),
            "[Added Associations]\ntext/plain=a.desktop;\n\n[Default Applications]\n\
             x-scheme-handler/semaphore=app.semaphorechat.semaphore.desktop\n"
        );
    }

    #[test]
    fn mimeapps_keeps_other_defaults_and_replaces_ours() {
        let existing = "[Default Applications]\ntext/html=firefox.desktop\n\
                        x-scheme-handler/semaphore=old.desktop\n\n[Added Associations]\nimage/png=a.desktop;\n";
        assert_eq!(
            with_default_handler(existing, MIME, ID).unwrap(),
            "[Default Applications]\ntext/html=firefox.desktop\n\
             x-scheme-handler/semaphore=app.semaphorechat.semaphore.desktop\n\n\
             [Added Associations]\nimage/png=a.desktop;\n"
        );
        let added = with_default_handler(
            "[Default Applications]\ntext/html=firefox.desktop\n\n[Other]\nx=y\n",
            MIME,
            ID,
        )
        .unwrap();
        assert_eq!(
            added,
            "[Default Applications]\ntext/html=firefox.desktop\n\
             x-scheme-handler/semaphore=app.semaphorechat.semaphore.desktop\n\n[Other]\nx=y\n"
        );
    }

    #[test]
    fn mimeapps_that_already_says_so_is_left_alone() {
        let existing = "[Default Applications]\nx-scheme-handler/semaphore=app.semaphorechat.semaphore.desktop\n";
        assert_eq!(with_default_handler(existing, MIME, ID), None);
    }

    #[test]
    fn removing_the_default_takes_only_our_line_and_only_when_it_is_ours() {
        let existing = "[Default Applications]\ntext/html=firefox.desktop\n\
                        x-scheme-handler/semaphore=app.semaphorechat.semaphore.desktop\n\n\
                        [Added Associations]\nimage/png=a.desktop;\n";
        assert_eq!(
            without_default_handler(existing, MIME, ID).unwrap(),
            "[Default Applications]\ntext/html=firefox.desktop\n\n\
             [Added Associations]\nimage/png=a.desktop;\n"
        );
        // Someone else's default isn't ours to take away, and an absent one is nothing to undo.
        assert_eq!(
            without_default_handler(
                "[Default Applications]\nx-scheme-handler/semaphore=other.desktop\n",
                MIME,
                ID
            ),
            None
        );
        assert_eq!(
            without_default_handler("[Default Applications]\ntext/html=x\n", MIME, ID),
            None
        );
        assert_eq!(default_handler("x-scheme-handler/semaphore=\n", MIME), None);
    }

    #[test]
    fn the_registry_values_open_the_exe_with_the_link() {
        let values = registry_values(Path::new(r"C:\Program Files\Semaphore\semaphore-app.exe"));
        assert!(values.contains(&(
            r"Software\Classes\semaphore".into(),
            "URL Protocol".into(),
            String::new()
        )));
        assert!(values.contains(&(
            r"Software\Classes\semaphore\shell\open\command".into(),
            String::new(),
            r#""C:\Program Files\Semaphore\semaphore-app.exe" -- "%1""#.into()
        )));
    }

    #[test]
    fn the_open_command_ends_options_and_the_old_form_is_still_ours() {
        let exe =
            Path::new(r"C:\Users\Ava\AppData\Local\Programs\Semaphore Chat\semaphore-app.exe");
        let current = open_command(&exe.display().to_string());
        assert_eq!(
            current,
            r#""C:\Users\Ava\AppData\Local\Programs\Semaphore Chat\semaphore-app.exe" -- "%1""#
        );
        assert_eq!(command_form(&current, exe), Some(CommandForm::Current));
        // What builds before `--` and their installer wrote: ours, to be rewritten.
        let legacy =
            r#""C:\Users\Ava\AppData\Local\Programs\Semaphore Chat\semaphore-app.exe" "%1""#;
        assert_eq!(command_form(legacy, exe), Some(CommandForm::Legacy));
        // The same file however Windows spells it.
        for spelling in [
            r#""c:\users\ava\appdata\local\programs\semaphore chat\SEMAPHORE-APP.EXE" -- "%1""#,
            r#""\\?\C:\Users\Ava\AppData\Local\Programs\Semaphore Chat\semaphore-app.exe" -- "%1""#,
            r#""C:/Users/Ava/AppData/Local/Programs/Semaphore Chat/semaphore-app.exe" "%1""#,
        ] {
            assert!(command_form(spelling, exe).is_some(), "{spelling}");
        }
        // Not ours: another program, extra arguments, another executable.
        for other in [
            r#""C:\Program Files\Semaphore Chat\Semaphore Chat.exe" "%1""#,
            r#""C:\Users\Ava\AppData\Local\Programs\Semaphore Chat\semaphore-app.exe" --server x "%1""#,
            r#""C:\Users\Ava\AppData\Local\Programs\Semaphore Chat\semaphore-app.exe" %1"#,
            r#"C:\Users\Ava\AppData\Local\Programs\Semaphore Chat\semaphore-app.exe "%1""#,
            "",
        ] {
            assert_eq!(command_form(other, exe), None, "{other}");
        }
        assert!(same_windows_path(
            r"\\?\UNC\srv\share\a.exe",
            r"\\SRV\share\A.exe"
        ));
        assert!(!same_windows_path(r"C:\a\b.exe", r"C:\a\c.exe"));
    }

    #[cfg(not(windows))]
    mod linux {
        use super::super::*;

        fn target(root: &Path) -> RegisterTarget {
            RegisterTarget {
                exe: "/opt/semaphore/semaphore-app".into(),
                data_home: root.join("data"),
                config_home: root.join("config"),
                data_dirs: vec![root.join("system")],
            }
        }

        fn temp_root(name: &str) -> PathBuf {
            let root =
                std::env::temp_dir().join(format!("semaphore-links-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            root
        }

        /// NAT-7: an entry an older build wrote (`"exe" %u`, no `--`) is still ours, and the
        /// next start rewrites it to `"exe" -- %u`; another program's entry is never touched.
        #[test]
        fn an_old_entry_is_ours_and_is_rewritten_with_the_separator() {
            let root = temp_root("legacy");
            let target = target(&root);
            assert_eq!(register(&target).unwrap(), Registered::Ours);
            let entry_path = root.join("data/applications/app.semaphorechat.semaphore.desktop");
            let current = std::fs::read_to_string(&entry_path).unwrap();
            assert!(!upgrade(&target).unwrap(), "already current");
            let legacy = current.replace(" -- %u", " %u");
            assert_ne!(legacy, current);
            std::fs::write(&entry_path, &legacy).unwrap();
            assert_eq!(status(&target).unwrap(), LinkStatus::Ours);
            assert!(upgrade(&target).unwrap());
            assert_eq!(std::fs::read_to_string(&entry_path).unwrap(), current);
            assert!(!upgrade(&target).unwrap());
            // Extra arguments, or another executable: not ours, and left alone.
            for other in [
                current.replace(" -- %u", " --server x %u"),
                current.replace("/opt/semaphore/semaphore-app", "/usr/bin/other"),
            ] {
                std::fs::write(&entry_path, &other).unwrap();
                assert_eq!(
                    status(&target).unwrap(),
                    LinkStatus::Another("app.semaphorechat.semaphore.desktop".into())
                );
                assert!(!upgrade(&target).unwrap());
                assert_eq!(std::fs::read_to_string(&entry_path).unwrap(), other);
            }
            std::fs::remove_dir_all(&root).unwrap();
        }

        #[test]
        fn registering_writes_the_entry_icon_and_default_then_nothing() {
            let root = temp_root("fresh");
            let target = target(&root);
            assert_eq!(register(&target).unwrap(), Registered::Ours);
            let entry_path = root.join("data/applications/app.semaphorechat.semaphore.desktop");
            let entry = std::fs::read_to_string(&entry_path).unwrap();
            assert!(entry.contains("Exec=/opt/semaphore/semaphore-app -- %u"));
            assert!(
                root.join("data/icons/hicolor/512x512/apps/app.semaphorechat.semaphore.png")
                    .is_file()
            );
            let mimeapps = std::fs::read_to_string(root.join("config/mimeapps.list")).unwrap();
            assert!(
                mimeapps.contains("x-scheme-handler/semaphore=app.semaphorechat.semaphore.desktop")
            );

            let before = std::fs::metadata(&entry_path).unwrap().modified().unwrap();
            assert_eq!(register(&target).unwrap(), Registered::Ours);
            assert_eq!(
                std::fs::metadata(&entry_path).unwrap().modified().unwrap(),
                before
            );

            // A moved AppImage rewrites the entry.
            let moved = RegisterTarget {
                exe: "/home/u/Apps/Semaphore.AppImage".into(),
                ..target
            };
            register(&moved).unwrap();
            assert!(
                std::fs::read_to_string(&entry_path)
                    .unwrap()
                    .contains("Semaphore.AppImage")
            );
            std::fs::remove_dir_all(&root).unwrap();
        }

        #[test]
        fn a_packaged_entry_owns_the_registration() {
            let root = temp_root("packaged");
            let packaged = root.join("system/applications/app.semaphorechat.semaphore.desktop");
            std::fs::create_dir_all(packaged.parent().unwrap()).unwrap();
            std::fs::write(&packaged, "[Desktop Entry]\n").unwrap();
            assert_eq!(
                register(&target(&root)).unwrap(),
                Registered::Packaged(packaged)
            );
            assert!(!root.join("data").exists());
            assert!(!root.join("config").exists());
            std::fs::remove_dir_all(&root).unwrap();
        }

        #[test]
        fn a_users_own_entry_is_kept_but_the_default_is_set() {
            let root = temp_root("foreign");
            let entry_path = root.join("data/applications/app.semaphorechat.semaphore.desktop");
            std::fs::create_dir_all(entry_path.parent().unwrap()).unwrap();
            std::fs::write(&entry_path, "[Desktop Entry]\nExec=mine %u\n").unwrap();
            register(&target(&root)).unwrap();
            assert_eq!(
                std::fs::read_to_string(&entry_path).unwrap(),
                "[Desktop Entry]\nExec=mine %u\n"
            );
            assert!(
                std::fs::read_to_string(root.join("config/mimeapps.list"))
                    .unwrap()
                    .contains("semaphore")
            );
            std::fs::remove_dir_all(&root).unwrap();
        }

        #[test]
        fn unregistering_takes_our_entry_icon_and_default_away_and_nothing_else() {
            let root = temp_root("unregister");
            let target = target(&root);
            register(&target).unwrap();
            let mimeapps_path = root.join("config/mimeapps.list");
            std::fs::write(
                &mimeapps_path,
                "[Default Applications]\ntext/html=firefox.desktop\n\
                 x-scheme-handler/semaphore=app.semaphorechat.semaphore.desktop\n",
            )
            .unwrap();
            assert_eq!(unregister(&target).unwrap(), Unregistered::Removed);
            assert_eq!(status(&target).unwrap(), LinkStatus::NotRegistered);
            assert_eq!(
                std::fs::read_to_string(&mimeapps_path).unwrap(),
                "[Default Applications]\ntext/html=firefox.desktop\n"
            );
            assert!(
                !root
                    .join("data/applications/app.semaphorechat.semaphore.desktop")
                    .exists()
            );
            assert!(
                !root
                    .join("data/icons/hicolor/512x512/apps/app.semaphorechat.semaphore.png")
                    .exists()
            );
            // Nothing left to undo, twice over.
            assert_eq!(unregister(&target).unwrap(), Unregistered::NotOurs);
            std::fs::remove_dir_all(&root).unwrap();
        }

        #[test]
        fn a_symlinked_mimeapps_list_is_managed_elsewhere_and_never_replaced() {
            let root = temp_root("symlink");
            let target = target(&root);
            let real = root.join("dotfiles/mimeapps.list");
            std::fs::create_dir_all(real.parent().unwrap()).unwrap();
            let theirs = "[Default Applications]\ntext/html=firefox.desktop\n";
            std::fs::write(&real, theirs).unwrap();
            std::fs::create_dir_all(root.join("config")).unwrap();
            let link = root.join("config/mimeapps.list");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            assert_eq!(
                status(&target).unwrap(),
                LinkStatus::ManagedElsewhere(link.clone())
            );
            assert_eq!(
                register(&target).unwrap(),
                Registered::ManagedElsewhere(link.clone())
            );
            assert!(
                std::fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink(),
                "the link is still a link"
            );
            assert_eq!(std::fs::read_to_string(&real).unwrap(), theirs);
            assert!(!root.join("data").exists(), "nothing else was written");
            assert_eq!(
                unregister(&target).unwrap(),
                Unregistered::ManagedElsewhere(link)
            );
            std::fs::remove_dir_all(&root).unwrap();
        }

        #[test]
        fn mimeapps_list_keeps_its_mode() {
            use std::os::unix::fs::PermissionsExt as _;
            let root = temp_root("mode");
            let target = target(&root);
            let mimeapps = root.join("config/mimeapps.list");
            std::fs::create_dir_all(mimeapps.parent().unwrap()).unwrap();
            std::fs::write(&mimeapps, "[Default Applications]\n").unwrap();
            std::fs::set_permissions(&mimeapps, std::fs::Permissions::from_mode(0o600)).unwrap();
            register(&target).unwrap();
            assert!(
                std::fs::read_to_string(&mimeapps)
                    .unwrap()
                    .contains("x-scheme-handler/semaphore=")
            );
            assert_eq!(
                std::fs::metadata(&mimeapps).unwrap().permissions().mode() & 0o777,
                0o600
            );
            std::fs::remove_dir_all(&root).unwrap();
        }

        #[test]
        fn our_own_entry_seen_through_xdg_data_dirs_is_not_a_package() {
            let root = temp_root("xdg-dirs");
            let target = RegisterTarget {
                data_dirs: vec![root.join("data"), root.join("system")],
                ..target(&root)
            };
            assert_eq!(register(&target).unwrap(), Registered::Ours);
            assert_eq!(status(&target).unwrap(), LinkStatus::Ours);
            assert_eq!(unregister(&target).unwrap(), Unregistered::Removed);
            // A package's entry elsewhere still owns it.
            let packaged = root.join("system/applications/app.semaphorechat.semaphore.desktop");
            std::fs::create_dir_all(packaged.parent().unwrap()).unwrap();
            std::fs::write(&packaged, "[Desktop Entry]\n").unwrap();
            assert_eq!(status(&target).unwrap(), LinkStatus::Packaged(packaged));
            std::fs::remove_dir_all(&root).unwrap();
        }

        const ELECTRON: &str = "semaphore-chat.desktop";
        const NATIVE: &str = "app.semaphorechat.semaphore.desktop";

        /// A .deb/.rpm install (the package's entry in the system directories) with `mimeapps`
        /// as the user's handler list.
        fn packaged_with(name: &str, mimeapps: Option<&str>) -> (PathBuf, RegisterTarget) {
            let root = temp_root(name);
            let packaged = root.join("system/applications").join(NATIVE);
            std::fs::create_dir_all(packaged.parent().unwrap()).unwrap();
            std::fs::write(&packaged, "[Desktop Entry]\n").unwrap();
            std::fs::create_dir_all(root.join("config")).unwrap();
            if let Some(text) = mimeapps {
                std::fs::write(root.join("config/mimeapps.list"), text).unwrap();
            }
            let target = target(&root);
            (root, target)
        }

        fn list(root: &Path) -> String {
            std::fs::read_to_string(root.join("config/mimeapps.list")).unwrap()
        }

        #[test]
        fn a_packaged_app_takes_the_default_back_from_electron_and_changes_nothing_else() {
            // CRLF, odd spacing, several handlers, Added/Removed Associations, no final newline.
            let before = "# mine\r\n[Added Associations]\r\nx-scheme-handler/semaphore=semaphore-chat.desktop;\r\n\r\n\
                          [Default Applications]\r\ntext/html=firefox.desktop;\r\n\
                          x-scheme-handler/semaphore = semaphore-chat.desktop;other.desktop; \r\n\r\n\
                          [Removed Associations]\r\nimage/png=semaphore-chat.desktop;";
            let (root, target) = packaged_with("takeover", Some(before));
            assert_eq!(
                status(&target).unwrap(),
                LinkStatus::Another(ELECTRON.into())
            );
            assert!(matches!(
                register(&target).unwrap(),
                Registered::Packaged(_)
            ));
            assert_eq!(
                list(&root),
                before.replace(
                    "semaphore = semaphore-chat.desktop;",
                    "semaphore = app.semaphorechat.semaphore.desktop;"
                )
            );
            assert!(matches!(status(&target).unwrap(), LinkStatus::Packaged(_)));
            assert!(!root.join("data").exists(), "no entry of our own");
            std::fs::remove_dir_all(&root).unwrap();
        }

        #[test]
        fn a_packaged_app_leaves_any_other_choice_alone() {
            for (name, text) in [
                (
                    "other",
                    Some("[Default Applications]\nx-scheme-handler/semaphore=mine.desktop\n"),
                ),
                (
                    "second",
                    Some(
                        "[Default Applications]\nx-scheme-handler/semaphore=mine.desktop;semaphore-chat.desktop\n",
                    ),
                ),
                (
                    "added",
                    Some(
                        "[Added Associations]\nx-scheme-handler/semaphore=semaphore-chat.desktop;\n",
                    ),
                ),
                (
                    "absent",
                    Some("[Default Applications]\ntext/html=firefox.desktop\n"),
                ),
                ("missing", None),
            ] {
                let (root, target) = packaged_with(&format!("leave-{name}"), text);
                assert!(
                    matches!(status(&target).unwrap(), LinkStatus::Packaged(_)),
                    "{name}"
                );
                assert!(
                    matches!(register(&target).unwrap(), Registered::Packaged(_)),
                    "{name}"
                );
                assert_eq!(
                    std::fs::read_to_string(root.join("config/mimeapps.list"))
                        .ok()
                        .as_deref(),
                    text,
                    "{name}"
                );
                std::fs::remove_dir_all(&root).unwrap();
            }
        }

        #[test]
        fn a_packaged_takeover_writes_through_a_symlinked_list() {
            use std::os::unix::fs::PermissionsExt as _;
            let (root, target) = packaged_with("takeover-link", None);
            let real = root.join("dotfiles/mimeapps.list");
            std::fs::create_dir_all(real.parent().unwrap()).unwrap();
            std::fs::write(
                &real,
                format!("[Default Applications]\nx-scheme-handler/semaphore={ELECTRON}\n"),
            )
            .unwrap();
            std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
            let link = root.join("config/mimeapps.list");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            register(&target).unwrap();
            assert!(
                std::fs::symlink_metadata(&link)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(
                std::fs::read_to_string(&real).unwrap(),
                format!("[Default Applications]\nx-scheme-handler/semaphore={NATIVE}\n")
            );
            assert_eq!(
                std::fs::metadata(&real).unwrap().permissions().mode() & 0o777,
                0o600
            );
            std::fs::remove_dir_all(&root).unwrap();
        }

        #[test]
        fn a_read_only_list_is_not_replaced() {
            use std::os::unix::fs::PermissionsExt as _;
            let theirs = format!("[Default Applications]\nx-scheme-handler/semaphore={ELECTRON}\n");
            let (root, target) = packaged_with("takeover-ro", Some(&theirs));
            let path = root.join("config/mimeapps.list");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).unwrap();
            assert!(register(&target).is_err(), "reported, for the log");
            assert_eq!(list(&root), theirs);
            std::fs::remove_dir_all(&root).unwrap();
        }

        /// The counterpart is `nativeLinkEntry` in `frontend/electron/native-move.ts`: it reads
        /// this entry id from `mimeapps.list` (`NATIVE_DESKTOP_ID`) and takes the program from
        /// `Exec=` (`execProgram`); Electron's own id is its `executableName`
        /// (`frontend/electron-builder.yml`).
        #[test]
        fn what_electron_reads_is_pinned() {
            assert_eq!(format!("{APP_ID}.desktop"), NATIVE);
            assert_eq!(ELECTRON_DESKTOP_ID, ELECTRON);
            let root = temp_root("pin");
            let target = RegisterTarget {
                exe: "/home/u/Apps/Semaphore.AppImage".into(),
                ..target(&root)
            };
            register(&target).unwrap();
            assert_eq!(
                list(&root),
                format!("[Default Applications]\nx-scheme-handler/semaphore={NATIVE}\n")
            );
            let entry =
                std::fs::read_to_string(root.join("data/applications").join(NATIVE)).unwrap();
            assert!(entry.starts_with("[Desktop Entry]\n"));
            assert!(
                entry.contains("\nExec=/home/u/Apps/Semaphore.AppImage -- %u\n"),
                "{entry}"
            );
            std::fs::remove_dir_all(&root).unwrap();
        }

        /// `XDG_CONFIG_HOME` and `XDG_DATA_HOME` decide where the files are. In a child process,
        /// so no other test sees the changed environment.
        #[test]
        fn the_xdg_variables_place_the_files() {
            const CHILD: &str = "SEMAPHORE_TEST_XDG_CHILD";
            if std::env::var_os(CHILD).is_some() {
                let target = RegisterTarget::from_env().unwrap();
                assert_eq!(target.config_home, Path::new("/xdg-test/config"));
                assert_eq!(target.data_home, Path::new("/xdg-test/data"));
                return;
            }
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "links::tests::linux::the_xdg_variables_place_the_files",
                ])
                .env(CHILD, "1")
                .env("HOME", "/xdg-test/home")
                .env("XDG_CONFIG_HOME", "/xdg-test/config")
                .env("XDG_DATA_HOME", "/xdg-test/data")
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&child.stdout);
            assert!(child.status.success() && out.contains("1 passed"), "{out}");
        }

        #[test]
        fn a_quoted_entry_is_rewritten_unquoted_once() {
            let root = temp_root("quoted");
            let target = target(&root);
            register(&target).unwrap();
            let entry_path = root.join("data/applications").join(NATIVE);
            let current = std::fs::read_to_string(&entry_path).unwrap();
            for args in [" -- %u", " %u"] {
                let old = current.replace(
                    "Exec=/opt/semaphore/semaphore-app -- %u",
                    &format!("Exec=\"/opt/semaphore/semaphore-app\"{args}"),
                );
                assert_ne!(old, current);
                std::fs::write(&entry_path, &old).unwrap();
                assert_eq!(status(&target).unwrap(), LinkStatus::Ours);
                assert!(upgrade(&target).unwrap());
                assert_eq!(std::fs::read_to_string(&entry_path).unwrap(), current);
                assert!(!upgrade(&target).unwrap());
            }
            // An entry the user wrote is not "upgraded", at this start or any other.
            let own = "[Desktop Entry]\nExec=\"/opt/semaphore/semaphore-app\" %u\n";
            std::fs::write(&entry_path, own).unwrap();
            assert!(!upgrade(&target).unwrap());
            assert_eq!(std::fs::read_to_string(&entry_path).unwrap(), own);
            std::fs::remove_dir_all(&root).unwrap();
        }

        #[test]
        fn another_apps_registration_is_left_alone() {
            let root = temp_root("not-ours");
            let target = target(&root);
            let mimeapps = root.join("config/mimeapps.list");
            std::fs::create_dir_all(mimeapps.parent().unwrap()).unwrap();
            let other = "[Default Applications]\nx-scheme-handler/semaphore=electron.desktop\n";
            std::fs::write(&mimeapps, other).unwrap();
            assert_eq!(
                status(&target).unwrap(),
                LinkStatus::Another("electron.desktop".into())
            );
            assert_eq!(unregister(&target).unwrap(), Unregistered::NotOurs);
            assert_eq!(std::fs::read_to_string(&mimeapps).unwrap(), other);
            std::fs::remove_dir_all(&root).unwrap();
        }

        #[test]
        fn a_packages_registration_is_not_removed_and_a_users_entry_stays() {
            let root = temp_root("package-remove");
            let links = target(&root);
            let packaged = root.join("system/applications/app.semaphorechat.semaphore.desktop");
            std::fs::create_dir_all(packaged.parent().unwrap()).unwrap();
            std::fs::write(&packaged, "[Desktop Entry]\n").unwrap();
            assert_eq!(
                unregister(&links).unwrap(),
                Unregistered::Packaged(packaged.clone())
            );
            assert!(packaged.is_file());
            std::fs::remove_dir_all(&root).unwrap();

            // Our id, but written by the user: their entry stays, and `status` doesn't call the
            // registration ours, so unregistering touches nothing.
            let root = temp_root("foreign-remove");
            let links = target(&root);
            let entry = root.join("data/applications/app.semaphorechat.semaphore.desktop");
            std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
            std::fs::write(&entry, "[Desktop Entry]\nExec=mine %u\n").unwrap();
            std::fs::create_dir_all(root.join("config")).unwrap();
            std::fs::write(
                root.join("config/mimeapps.list"),
                "[Default Applications]\nx-scheme-handler/semaphore=app.semaphorechat.semaphore.desktop\n",
            )
            .unwrap();
            assert!(matches!(status(&links).unwrap(), LinkStatus::Another(_)));
            assert_eq!(unregister(&links).unwrap(), Unregistered::NotOurs);
            assert!(entry.is_file());
            std::fs::remove_dir_all(&root).unwrap();
        }
    }
}
