# Desktop and Android apps

Semaphore Chat has native apps for Windows, Linux and Android. These links always download the newest version:

| Platform | Download |
|----------|----------|
| **Windows** 10/11 x64 | [Semaphore-Chat-Windows.exe](https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/Semaphore-Chat-Windows.exe) |
| **Linux**, any distribution (x86_64) | [Semaphore-Chat-Linux.AppImage](https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/Semaphore-Chat-Linux.AppImage) |
| **Linux**, Debian/Ubuntu | [Semaphore-Chat-Linux.deb](https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/Semaphore-Chat-Linux.deb) |
| **Linux**, Fedora/openSUSE | [Semaphore-Chat-Linux.rpm](https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/Semaphore-Chat-Linux.rpm) |
| **Android** 8.0 or later (arm64) | [Semaphore-Chat-Android.apk](https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/Semaphore-Chat-Android.apk) |

Every file, with its version in the name, is on the [latest release page](https://github.com/semaphore-chat/semaphore-chat/releases/latest).

!!! note "macOS and iOS"
    There is no macOS or iOS app yet. Use the web app; on iPhone and iPad, [add it to the Home Screen](#iphone-and-ipad).

## Install the native app

=== "Windows"

    Run `Semaphore-Chat-Windows.exe`. The app is not code-signed yet, so Windows may show "Windows protected your PC".
    Choose **More info**, then **Run anyway**. You don't need to turn off Windows Defender.

    !!! warning "If Smart App Control blocks it"
        Some Windows 11 computers have **Smart App Control** turned on. It blocks apps that are not code-signed, and
        Windows has no way to allow just one. Use Semaphore Chat in your browser instead: Chrome and Edge can install it
        as an app from the address bar. Turning Smart App Control off would let the app run, but Windows then stops
        blocking other unrecognized programs too.

=== "Linux (AppImage)"

    ```bash
    chmod +x Semaphore-Chat-Linux.AppImage
    ./Semaphore-Chat-Linux.AppImage
    ```

    The AppImage updates itself.

=== "Linux (Debian/Ubuntu)"

    ```bash
    sudo apt install ./Semaphore-Chat-Linux.deb
    ```

    When there is an update, the app downloads the new package and shows the command that installs it, with a button that copies it.

=== "Linux (Fedora/openSUSE)"

    ```bash
    sudo dnf install ./Semaphore-Chat-Linux.rpm      # openSUSE: sudo zypper install
    ```

    When there is an update, the app downloads the new package and shows the command that installs it, with a button that copies it.

=== "Android"

    Open `Semaphore-Chat-Android.apk` on your phone and allow the install when Android asks. The app updates itself
    from then on. There is no Play Store or F-Droid listing.

The apps need a server on version 0.16.0 or later.

## iPhone and iPad

There is no app in the App Store. The web app installs to the Home Screen and can send notifications from there. Your server must be served over HTTPS.

1. Open your server's address in **Safari**.
2. Tap **Share**, then **Add to Home Screen**.
3. Open Semaphore Chat from the Home Screen and sign in (the Home Screen app does not share Safari's sign-in).
4. Turn notifications on when the app offers it, or under **Settings > Notifications**. Notifications need iOS or iPadOS 16.4 or later, and work only from the Home Screen app.

If notifications don't arrive, check the server's [`VAPID_SUBJECT`](push-notifications.md).

## Server address and sign-in

On first launch of a native app, enter your server's address (e.g. `https://semaphore-chat.example.com`).

To sign in with your browser's password manager instead of typing your password, use **Sign in with browser**: see [Sign in with browser](desktop-browser-sign-in.md). To sign in on a phone with a QR code or eight-letter code shown by a device where you are already signed in, see [Sign in with a code](sign-in-with-a-code.md).

## Several servers

The desktop app can be signed in to several servers at once. Each keeps its own account, messages and notifications. The Android app is signed in to one server at a time.

- **Add a server:** open **All communities** in the dock and choose **Add a server**, or use **Settings**. Enter the address and sign in. Nothing is saved until the sign-in succeeds, and **Cancel** leaves nothing behind.
- **Dock and lists:** with two or more servers, communities are grouped by server, and the inbox and friends show all of them together. Pin up to six communities to the dock from a community's menu, and drag them to reorder.
- **Server menu:** the button beside a server's name in **All communities** opens its settings, turns its notifications off on this device, copies its address, or removes it.
- **Remove a server:** this signs you out of it and deletes what the app keeps about it on this computer. Your account and messages stay on the server. If the server can't be reached, it is still removed here, and the session may stay listed on the server until it expires.

## Uninstall

See [Uninstall the apps](uninstall.md), which also lists what data stays on your computer or phone.

## Privacy and code signing

- [Privacy statement](../privacy.md): what the apps store and send, and how to turn each connection off.
- [Code signing policy](../code-signing-policy.md): the Windows downloads are not code-signed yet.

## Coming from the Electron app

The older Electron desktop app is no longer built; 0.16.1 was its last version, and it gets no more updates. Install the
app above. On its first start it can take over your server address and some settings (close to tray, the volume you set
per person, and voice settings) from an Electron app that was at least 0.15.0 and had been run on the same computer. You
sign in again. Once the new app opens, uninstall the old one.

On Windows both apps are listed as "Semaphore Chat" under **Settings > Apps**, so go by the folder instead:

1. Make sure the new app is version 0.15 or later. Earlier versions of it shared the old app's folder and uninstaller name.
2. Open `%LOCALAPPDATA%\Programs\Semaphore Chat`, or `C:\Program Files\Semaphore Chat` if the old app was installed for
   all users.
3. If there is a `semaphore-app.exe` in it, stop: that is the new app. Update it first, which moves it to its own folder.
4. Run `Uninstall Semaphore Chat.exe`.

### If Windows blocks the old app's uninstaller

Smart App Control can block the uninstaller too. You can then remove the old app by hand:

1. Quit it: right-click its tray icon and choose **Quit**, or end `Semaphore Chat.exe` in Task Manager.
2. Delete the `Semaphore Chat` folder from the steps above, after the same check: no `semaphore-app.exe` in it.
3. Delete its shortcuts on the desktop and in the Start menu. The new app's shortcut has the same name, so look at
   **Properties > Target** first and delete only the ones that end in `Semaphore Chat.exe`.
4. To remove it from the list of installed apps, open Registry Editor and go to
   `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Uninstall` (`HKEY_LOCAL_MACHINE` if it was installed for
   all users). Delete the entry whose `UninstallString` names `Uninstall Semaphore Chat.exe`, and no other.

Keep `%APPDATA%\Semaphore Chat` until the new app has started once, because it reads your old settings from there. Leave
folders named `semaphorechat` and `Programs\Semaphore` alone: they belong to the new app.

## Deep links

The desktop app registers the `semaphore://` URL scheme, so links can open the app directly to a specific community, channel, direct message, or invite instead of your browser:

| Link form | Opens |
|-----------|-------|
| `semaphore://community/<communityId>` | A community |
| `semaphore://community/<communityId>/channel/<channelId>` | A specific channel |
| `semaphore://direct-messages` | Your direct messages inbox |
| `semaphore://direct-messages/<dmGroupId>` | A specific DM/group DM |
| `semaphore://join/<inviteCode>` | An invite (works even if you're signed out — you'll be prompted to sign in or register, then join) |

If you're signed out when you click a community, channel, or DM link, the app takes you to sign-in first and opens the link automatically once you're signed in.

## Saved sign-in

The desktop app keeps your session in the operating system's credential store: Credential Manager on Windows, and on Linux a Secret Service such as GNOME Keyring or KWallet.

## Desktop-only features

The desktop app includes capabilities not available in the browser:

- **Screen sharing** with system audio
- **System tray**: close to tray
- **Native notifications**
