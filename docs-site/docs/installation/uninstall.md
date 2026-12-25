# Uninstall the apps

Sign out first. That ends your session on the server and removes the saved sign-in token. Uninstalling an app does not
delete your account or anything on the server.

!!! warning "Not tried on a real Windows computer"
    The Windows steps below were written from the installer's script and the app's source code. Nobody has yet followed
    them on a real Windows computer.

## Windows, installed with the installer

*Not tried on a real Windows computer.*

1. Open **Settings > Apps > Installed apps**, find **Semaphore Chat** (followed by a version) and choose **Uninstall**.
   If the app is running, the uninstaller asks to close it.

This removes the program folder's files (by default `%LOCALAPPDATA%\Programs\Semaphore`), the shortcuts, the entry in
the list of apps and the `semaphore://` link registration.

It **keeps** your data. To delete it too:

1. Delete the folders `%APPDATA%\semaphorechat\semaphore` (settings, logs, crash reports, the downloaded OpenH264,
   opened attachments) and `%LOCALAPPDATA%\semaphorechat\semaphore` (downloaded updates).
2. In **Credential Manager > Windows Credentials**, remove the entries whose name contains
   `app.semaphorechat.semaphore`.
3. In Registry Editor, delete `HKEY_CURRENT_USER\Software\Classes\AppUserModelId\app.semaphorechat.semaphore` (the
   name and icon used for notifications).

## Windows, portable zip

*Not tried on a real Windows computer.*

1. Quit the app: right-click its tray icon and choose **Quit**.
2. Delete the folder you unpacked.
3. In Registry Editor, delete `HKEY_CURRENT_USER\Software\Classes\semaphore` if its `shell\open\command` points into
   that folder.
4. To delete your data, follow the three steps for the installer above. An installed copy and the zip share the same
   data, so keep it if you still use the other one.

## Linux, AppImage

1. In the app's settings, under **Desktop app**, turn off **Open semaphore:// links with this app**. This removes the
   menu entry, icon and link registration that the app created.
2. Quit the app from its tray icon.
3. Delete the AppImage file, and the `.old` file beside it if an update left one.

If you already deleted the AppImage, remove these by hand:
`~/.local/share/applications/app.semaphorechat.semaphore.desktop`,
`~/.local/share/icons/hicolor/512x512/apps/app.semaphorechat.semaphore.png` and the line for
`x-scheme-handler/semaphore` in `~/.config/mimeapps.list`.

Then see [your data on Linux](#your-data-on-linux).

## Linux, .deb (Debian, Ubuntu)

```bash
sudo apt remove semaphore-chat-native
```

Then see [your data on Linux](#your-data-on-linux).

## Linux, .rpm (Fedora, openSUSE)

```bash
sudo dnf remove semaphore-chat-native      # openSUSE: sudo zypper remove semaphore-chat-native
```

Then see [your data on Linux](#your-data-on-linux).

## Your data on Linux

Removing the app keeps your data. To delete it:

- `~/.local/share/semaphore` (settings, logs, crash reports, the downloaded OpenH264, opened attachments)
- `~/.cache/semaphore` (downloaded updates)
- In your keyring app (for example Seahorse or KWalletManager), the entries for `app.semaphorechat.semaphore`

If you set `XDG_DATA_HOME` or `XDG_CACHE_HOME`, the folders are under those instead.

## Android

Press and hold the app's icon and choose **Uninstall**, or go to **Settings > Apps > Semaphore Chat > Uninstall**.
Android deletes the app's private data with it. Files, photos and videos you saved to the phone stay. A UnifiedPush
app you installed for notifications is separate; uninstall it too if nothing else uses it.
