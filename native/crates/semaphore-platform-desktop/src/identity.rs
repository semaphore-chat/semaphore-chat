//! The app's identity as Windows shows it, beyond the process AppUserModelID gpui sets.
//!
//! - Toasts: gpui registers `HKCU\Software\Classes\AppUserModelId\<id>` with a display name only,
//!   so a toast showed the generic icon. [`register`] adds `IconUri`, a PNG of the app icon
//!   written to the data directory (an exe resource can't be named there).
//! - The taskbar: the process sets an explicit AppUserModelID, so a Start menu shortcut without
//!   the same ID is a different app to the taskbar, and a pinned shortcut and the running window
//!   show as two buttons. The installer's stock NSIS can't set a shortcut's ID, so the app stamps
//!   it on the installer's Start menu shortcut, only when that shortcut starts this exe.
//!
//! Elsewhere this does nothing: Linux takes the icon from the desktop entry.

use std::path::Path;

/// The name the OS shows for the app: Electron's productName, the installer, Android's label.
pub const DISPLAY_NAME: &str = "Semaphore Chat";

/// Registers the toast icon and fixes up the Start menu shortcut, on a thread of its own (COM and
/// file IO stay off the UI thread). Failures are logged, never fatal.
pub fn register(data_dir: &Path) {
    #[cfg(windows)]
    {
        let data_dir = data_dir.to_owned();
        let _ = std::thread::Builder::new()
            .name("app-identity".into())
            .spawn(move || windows::register(&data_dir));
    }
    #[cfg(not(windows))]
    let _ = data_dir;
}

#[cfg(windows)]
mod windows {
    use std::path::{Path, PathBuf};

    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::StructuredStorage::{
        PROPVARIANT, PropVariantClear, PropVariantToStringAlloc,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize, IPersistFile, STGM, STGM_READ, STGM_READWRITE,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{
        FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, SHStrDupW, ShellLink,
    };
    use windows::core::{HSTRING, Interface, PCWSTR};

    use crate::icon::ICON_PNG;
    use crate::links::{APP_ID, set_registry_value};

    use super::DISPLAY_NAME;

    /// The installer's Start menu shortcut (installer.nsi, START_MENU_LINK, and
    /// START_MENU_ALT_LINK where the Electron app has the first name).
    const SHORTCUT_NAMES: [&str; 2] = ["Semaphore Chat.lnk", "Semaphore.lnk"];

    pub(super) fn register(data_dir: &Path) {
        if let Err(error) = toast_icon(data_dir) {
            log::warn!("toast icon not registered: {error}");
        }
        match stamp_shortcut() {
            Ok(Some(path)) => log::info!("set the AppUserModelID on {}", path.display()),
            Ok(None) => {}
            Err(error) => log::warn!("Start menu shortcut not updated: {error}"),
        }
    }

    fn toast_icon(data_dir: &Path) -> Result<(), String> {
        let icon = data_dir.join("app-icon.png");
        if std::fs::read(&icon).ok().as_deref() != Some(ICON_PNG) {
            std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
            std::fs::write(&icon, ICON_PNG).map_err(|e| format!("{}: {e}", icon.display()))?;
        }
        let subkey = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
        set_registry_value(&subkey, "DisplayName", DISPLAY_NAME).map_err(|e| e.to_string())?;
        set_registry_value(&subkey, "IconUri", &icon.display().to_string())
            .map_err(|e| e.to_string())
    }

    /// The shortcut, when one exists and starts this exe; `Ok(Some)` when its ID was changed.
    fn stamp_shortcut() -> Result<Option<PathBuf>, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        // SAFETY: COM on this thread for the calls below, released at the end.
        let initialised = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let result = programs_dir().and_then(|programs| {
            // The folder NSIS's $SMPROGRAMS names, wherever policy redirected it.
            for name in SHORTCUT_NAMES {
                let shortcut = programs.join(name);
                if shortcut.is_file() && stamp(&shortcut, &exe)? {
                    return Ok(Some(shortcut));
                }
            }
            Ok(None)
        });
        if initialised {
            // SAFETY: balances the successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
        result
    }

    /// The user's Start menu Programs folder (FOLDERID_Programs).
    fn programs_dir() -> Result<PathBuf, String> {
        // SAFETY: the returned string is CoTaskMem-allocated and freed here.
        unsafe {
            let path = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None)
                .map_err(|e| format!("SHGetKnownFolderPath: {e}"))?;
            let text = path.to_string();
            CoTaskMemFree(Some(path.0 as _));
            text.map(PathBuf::from).map_err(|e| e.to_string())
        }
    }

    fn error(what: &str, e: windows::core::Error) -> String {
        format!("{what}: {e}")
    }

    /// The shortcut, loaded with `mode`, with its property store.
    ///
    /// # Safety
    /// COM must be initialised on this thread.
    unsafe fn open(
        shortcut: &Path,
        mode: STGM,
    ) -> Result<(IShellLinkW, IPersistFile, IPropertyStore), String> {
        // SAFETY: plain COM calls on interfaces created here.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| error("ShellLink", e))?;
            let file: IPersistFile = link.cast().map_err(|e| error("IPersistFile", e))?;
            file.Load(&HSTRING::from(shortcut.as_os_str()), mode)
                .map_err(|e| error("Load", e))?;
            let store: IPropertyStore = link.cast().map_err(|e| error("IPropertyStore", e))?;
            Ok((link, file, store))
        }
    }

    /// Checks read-only first; opens the shortcut for writing only when it is ours and lacks the
    /// ID, so a stamped (or read-only) shortcut costs one read per start.
    fn stamp(shortcut: &Path, exe: &Path) -> Result<bool, String> {
        // SAFETY: COM is initialised by the caller; every PROPVARIANT and CoTaskMem string is
        // freed before returning.
        unsafe {
            let (link, _file, store) = open(shortcut, STGM_READ)?;

            // Someone else's shortcut with our name: leave it alone.
            let mut target = [0u16; 1024];
            link.GetPath(&mut target, std::ptr::null_mut(), 0)
                .map_err(|e| error("GetPath", e))?;
            let end = target.iter().position(|&c| c == 0).unwrap_or(target.len());
            let target = String::from_utf16_lossy(&target[..end]);
            if !same_path(Path::new(&target), exe) {
                return Ok(false);
            }

            let mut current = store
                .GetValue(&PKEY_AppUserModel_ID)
                .map_err(|e| error("GetValue", e))?;
            let already = match PropVariantToStringAlloc(&current) {
                Ok(text) => {
                    let same = text.to_string().is_ok_and(|text| text == APP_ID);
                    CoTaskMemFree(Some(text.0 as _));
                    same
                }
                Err(_) => false,
            };
            let _ = PropVariantClear(&mut current);
            if already {
                return Ok(false);
            }
            drop((link, _file, store));

            let (_link, file, store) = open(shortcut, STGM_READWRITE)?;
            let mut value = PROPVARIANT::default();
            let id = HSTRING::from(APP_ID);
            let text = SHStrDupW(PCWSTR(id.as_ptr())).map_err(|e| error("SHStrDupW", e))?;
            (*value.Anonymous.Anonymous).vt = VT_LPWSTR;
            (*value.Anonymous.Anonymous).Anonymous.pwszVal = text;
            let set = store.SetValue(&PKEY_AppUserModel_ID, &value);
            let _ = PropVariantClear(&mut value);
            set.map_err(|e| error("SetValue", e))?;
            store.Commit().map_err(|e| error("Commit", e))?;
            file.Save(PCWSTR::null(), true)
                .map_err(|e| error("Save", e))?;
            Ok(true)
        }
    }

    /// Paths compared as Windows does: case-insensitively, after resolving what can be resolved.
    fn same_path(a: &Path, b: &Path) -> bool {
        let canonical = |path: &Path| {
            std::fs::canonicalize(path)
                .unwrap_or_else(|_| path.to_owned())
                .to_string_lossy()
                .to_lowercase()
        };
        canonical(a) == canonical(b)
    }
}
