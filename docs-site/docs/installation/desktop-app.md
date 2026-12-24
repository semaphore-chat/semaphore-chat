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
    There is no macOS or iOS app yet. Use the web app, which you can add to the home screen on iPhone and iPad.

## Install the native app

=== "Windows"

    Run `Semaphore-Chat-Windows.exe`. The installer is not code-signed yet, so Windows may warn you before it starts.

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

On first launch, enter your server's address (e.g. `https://semaphore-chat.example.com`).

To sign in with your browser's password manager instead of typing your password, use **Sign in with browser**: see [Sign in with browser](desktop-browser-sign-in.md). The app is signed in to one server at a time.

## Coming from the Electron app

The older Electron desktop app is no longer built; 0.16.0 was its last version. It gets no more updates, and its update
check reports an error. Install the app above. On its first start it can take over your server address and some settings
(close to tray, the volume you set per person, and voice settings) from an Electron app that was at least 0.15.0 and had
been run on the same computer. You sign in again. Then uninstall the old app.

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
