# Privacy

Semaphore Chat is self-hosted. The project runs no chat service, and neither the apps nor the server send telemetry or
usage statistics to the project.

You connect to a server that someone runs: you, a friend or your organization. Its operator is responsible for what is
on it and can read it. Messages, files and calls are **not end-to-end encrypted**.

## What a server stores

- Your account: username, display name, email address if you give one, a hash of your password, avatar and banner.
- What you do there: messages, direct messages, files, reactions, read state, memberships, roles, settings and
  moderation records.
- Your sign-ins: device name, browser or app identification, IP address and when each was last used.
- Push subscriptions, if you use push notifications.
- Server logs. A failed attempt to join a voice channel is reported by the app to your server and written to its log.
- Screen share recordings, only where the server runs the replay recorder and the person sharing turns replay capture
  on. See [Replay buffer](architecture/replay-buffer.md).

How long data is kept, and backups, are up to the operator.

## Connections the server makes

| What | Goes to | Turning it off (operator) |
|---|---|---|
| Link previews: the server reads a page linked in a message. For YouTube, Vimeo, Spotify, SoundCloud, Flickr and TikTok links it also asks that service for details. | The linked site | There is no setting for this |
| GIF search: your search words and the server's API key. The request comes from the server, not from your device. | [Giphy](https://giphy.com) | Off unless `GIPHY_API_KEY` is set |
| Push notifications, encrypted for your device, which can include message text | The push service your browser or device chose (for example your browser vendor's, or an ntfy server) | Only devices that subscribed get them |
| Password reset email | The operator's mail server | Off unless SMTP is configured |
| File storage and voice | The S3 storage and LiveKit server the operator configured | The operator's choice |

The server has an optional metrics endpoint, off unless `METRICS_ENABLED=true`. It is read by the operator's own
monitoring; nothing is sent from it.

## Connections the apps make to other systems

Besides your server (and its voice server), the apps and the web app do the following. Each of these sites sees your IP
address.

| What | Goes to | Turning it off |
|---|---|---|
| **Desktop app update check**, a few seconds after start and then every hour. The request carries the app's version. When there is a new version, installed copies (installer, AppImage, .deb, .rpm) download it. The portable Windows zip only tells you. | GitHub | Settings > Desktop app > turn off **Check for updates automatically** |
| **Android app update check**, when the app starts and while it runs, at most every six hours. The request carries the app and Android versions. | GitHub | Settings > Updates > turn off **Check for updates automatically** |
| **H.264 encoder** (desktop only): on a computer without one of its own, the app downloads Cisco's OpenH264 | Cisco (`ciscobinary.openh264.org`) | Settings > Voice & video > turn off **Use Cisco's H.264 encoder (OpenH264)** |
| **Pictures from other sites**: link preview pictures and site icons, GIFs, webhook avatars | The site that hosts each picture, including Giphy | Settings > Privacy > turn off **Load pictures and previews from other sites** |
| **GIF picker in the web app**: its previews load while you browse it, even with the setting above off | Giphy | Don't open the GIF picker |
| **Push notifications** in the web app or on Android | Your browser's push service, or the UnifiedPush app you installed | Web: the push switch under Settings > Notifications. Android: turn off the app's notifications, or use no UnifiedPush app |

For GitHub's handling of requests, see
[GitHub's privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).
Cisco's license for OpenH264 is in [Third-party notices](third-party-notices.md). Links you open yourself, and sign-in
with your browser, open in your browser.

## What stays on your device

- Settings and the address of your server.
- Your sign-in token: in Credential Manager (Windows), a Secret Service such as GNOME Keyring or KWallet (Linux), or
  encrypted with an Android Keystore key.
- Log files, including voice events, and crash information. Network addresses are redacted. They are **not sent
  anywhere**; you can export them from the app and share them yourself. Rotated logs and older crash reports are removed
  after 14 days; the current log and the newest crash report are kept.

[Uninstalling](installation/uninstall.md) lists where these are and how to delete them.

## Voices in replays

When someone in your call has an app that is keeping the call's voices for a replay, the call says so ("Mike's replay
includes voices") and marks them with a small replay icon.

To keep your voice out, turn on **Settings > Privacy > Keep my voice out of replays**. It is off by default. Semaphore
Chat apps leave your voice out of replays when this is on. It can't stop someone using a changed app or another
recorder.

## This website

This documentation site is hosted on GitHub Pages. Your browser also loads fonts from Google Fonts, repository
information from GitHub, and pictures and videos from GitHub.

## Questions

Open an issue on [GitHub](https://github.com/semaphore-chat/semaphore-chat/issues).
