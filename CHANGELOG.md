# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.19.1] - 2027-01-01

**Security and bug fixes.** Update the server soon: it closes holes that let someone slow down or stop a server from outside.

### ⚠️ Breaking changes / upgrade checklist

- **Update the server.** There are no database migrations, no new environment variables and no proxy changes.

### Security

- The server's WebSocket library (`ws`) is updated to 8.23.4, which closes four denial-of-service holes: CVE-2026-162250, CVE-2026-162251, CVE-2026-162252 and CVE-2026-162253. (#1895)
- The Linux desktop app's D-Bus libraries have the fix for RUSTSEC-2026-0741: a malformed message from another program on the same desktop could crash the app. (#1894)

### Fixed

- **Android push notifications stay on when the server can't be asked**, for instance right after an app update or while it restarts, and come back by themselves. The notice about a permanent connection goes away once push works again. (#1888)

### Upgrade notes

- Pull the 0.19.1 images and restart the server. The apps update themselves, and can be updated before or after the server.

## [0.19.0] - 2026-12-28

**Sign in with a code, custom invite links, and several servers in the desktop app.** Sign in on a new device with a QR code or eight-letter code shown by one you are already signed in on, give each community its own readable invite link, pick an entrance sound for voice channels, set each channel's voice quality, and use several servers at once in the desktop app. The desktop capture dialog has a new replay trimmer.

### ⚠️ Breaking changes / upgrade checklist

- **Back up the database before you update.** There are 14 database migrations, all quick: (#1795, #1800, #1801, #1815, #1818, #1838, #1843, #1852, #1854, #1858, #1863)
  - sign-in with a code, custom invite links, voice channel bitrate and entrance sounds
  - keeping your voice out of replays, and a flag on clips that contain voices
  - groundwork for encrypted direct messages, switched off: device lists, sending keys and handover notes, sealed messages with their rules and indexes, sealed reactions and encrypted attachments. The new tables stay empty.
- **Update the server first.** The desktop and Android apps still need a server on 0.16.0 or newer. Code sign-in, custom invite links, entrance sounds and voice channel bitrate need a server on 0.19.0.
- **No new environment variables and no proxy changes are required.** Saved replay clips have a new default folder: when `REPLAY_CLIPS_PATH` is not set, new clips go in `replays` inside `FILE_UPLOAD_DEST` (on the Compose images, `/app/backend/uploads/replays`) instead of `/app/uploads/replays`, so they survive updates. The install examples now set `REPLAY_CLIPS_PATH`; if your Compose file has `REPLAY_SEGMENTS_PATH` but no `REPLAY_CLIPS_PATH`, follow the copy steps in the docs before updating. Clips saved earlier stay where they are. (#1860, #1812)
- **Sign-in with a code is on by default.** The server's public address must be reachable from phones (not `localhost`). Admins can turn it off under Admin > Sign-in. (#1801)

### Security

- Call tokens carry no permission for data messages. (#1872)
- Image and video tools run with fixed limits for memory, time and output. A file that can't be read within them gets no preview, and very large 10-bit (8K) videos get no preview. A soundboard upload answers "try again" when the server is busy with other media. (#1798)
- Password sign-in counts every try toward the rate limit before checking the password. Tries sent at once past the limit are answered 429. (#1850)
- The Linux desktop app skips unknown D-Bus header fields in both versions of its D-Bus library. (#1875)

### Added

#### Sign-in

- **Sign in with a code shown by a device you are already signed in on** on web, desktop and Android. Settings > Sessions > Sign in on your phone shows a QR code, the server's address and eight letters. The new device scans the QR code (Android, or the browser on HTTPS), opens the link, or types the letters; both screens show six digits to compare, and you approve or refuse on the signed-in device. (#1801, #1805, #1806, #1820, #1821, #1827, #1832, #1844)
- **The "Sign in with a code" switch** under Admin > Sign-in is on by default, on web, desktop and Android. (#1820, #1821, #1832)
- **New sign-in notices:** a password or provider sign-in from a device new to the account shows "signed in on another device" on the account's other sessions. Connecting a sign-in provider says a provider was connected and where to disconnect it. After signing in with a code, the apps show the account's name and username. (#1850)

#### Invites

- **Custom invite links:** a community can have one readable invite link such as `https://chat.example.com/#/join/our-name`, with no expiry and no use limit. Community settings > Invites shows the link, how many people joined through it and who it lets in; people who can edit the community and create invites can set, change or turn it off on web, desktop and Android. On an open server, new people can register through it; on an invite-only or closed server, it joins people who already have an account. (#1818, #1830, #1837, #1840, #1849)

#### Calls and voice

- **Entrance sounds:** pick one of a community's soundboard sounds to play when you join its voice channels, preview it, and turn other people's entrance sounds off under Settings > Voice & video on web, desktop and Android. Your own entrance plays for you too, and blocked people's entrance sounds stay silent. (#1854, #1856, #1859, #1861, #1862)
- **Voice channel bitrate:** a voice channel's settings have a Bitrate field from 8 to 384 kbps. Everyone in the channel sends voice at that rate, and a change reaches a call already in progress on web, desktop and Android. Left empty, each person's own Voice & video quality applies. (#1815, #1833)
- **Settings > Privacy has "Keep my voice out of replays"** on the web and Android, ready for a later release: replays don't record voices yet. (#1795, #1804, #1809)

#### Desktop app

- **Several servers in one desktop app:** add a server from All communities or Settings, and remove one from its menu; each server keeps its own account, events, notifications, calls and place. With two or more servers there is one inbox, a friends page grouped by server, grouped settings, pinned communities from all servers in the dock (up to six, drag to reorder), and a notification switch for each server. Android and the web app remain signed in to one server at a time. (#1811, #1841, #1855)

#### Replays

- **New replay trimmer in the desktop capture dialog:** drag the picture to look around, choose Last 30 s, 1 min or 5 min, and move two ends and a playhead on a zoomable timeline with Start here, Play and End here. Space plays and I and O set the start and end. Capture takes the replay as it was when the dialog opened or when Last was last pressed. The old trim view, the 2, 10, 15 and 20 minute choices, loop and Refresh are gone. With no preview, the server's recorder sends the last minute in place of 30 seconds, and the button says "Capture 1 min." (#1836)

### Changed

- **Answering a call is green in every theme,** including themes with a red accent. Answer uses a new positive button style on web, desktop and Android. (#1796)
- **Saved replay clips go in `replays` inside `FILE_UPLOAD_DEST` by default** when `REPLAY_CLIPS_PATH` is not set, so they survive updates. Clips saved earlier are still found where they were saved. (#1860)
- **Docs:** updated install and backup steps, sign-in with a code, the desktop and Android pictures, and the license FAQ removed. (#1808, #1812, #1816, #1845)
- Internal changes: tests, refactors, groundwork and CI (#1787, #1831, #1878, #1886); groundwork for encrypted direct messages, switched off (#1766, #1834, #1835, #1838, #1839, #1843, #1848, #1852, #1857, #1858, #1863, #1864, #1866, #1867, #1868, #1869, #1871, #1873, #1876, #1877, #1879, #1881, #1882, #1883, #1884, #1885); groundwork for replays recorded on your own computer, switched off (#1799, #1800, #1803, #1810, #1817, #1819, #1822, #1846, #1853); the project website, not public yet (#1823, #1825, #1842, #1874)

### Fixed

#### All apps

- iPhone photos stored as tiled HEIC get a thumbnail and their right dimensions. (#1802)
- Invites follow the account and community they belong to: an invite made by someone banned from the server answers as an invalid invite while the ban lasts, and works again when the ban is lifted or runs out. A community the creator is banned from is left out. Deleting an account disables the invites it made, and deleting a community deletes invites that named only it. (#1814)

#### Desktop and Android apps

- A later failed read of appearance settings keeps the answer already shown, so pictures from other sites stay as they were and Settings > Privacy keeps its rows. (#1817)

#### Web app

- A new iPhone Home Screen app or Mac Dock app of Semaphore Chat shows the sign-in page instead of using Safari's copied session, so Safari stays signed in; after one sign-in the app has its own session. (#1807)

#### Desktop app

- Mute, unmute and a moderator's mute reach the server in order, so the last change is the state the server keeps and the microphone doesn't show open while the server has it muted. (#1851)

#### Android app

- The entrance sound sheet shows sounds that arrive while it opens. (#1880)
- A window that changes size while a channel is being picked no longer opens a channel by itself. (#1865)
- Calls send no data messages of their own (LiveKit's call metrics are off), so a call does a little less work in the background. (#1870)

### Upgrade notes

1. **Back up the database.** Then pull the new images (or upgrade the chart). The 14 migrations run with the update. If an encrypted-message index migration is interrupted, follow the commands at the top of its `migration.sql`, then run the migrations again.
2. Update the apps after the server: the desktop and Android apps offer the update themselves.
3. Docker Compose installs without `REPLAY_CLIPS_PATH`: new clips go in the uploads folder by themselves. To keep clips saved earlier across container updates, follow the copy steps in the docs before you update.
4. To sign in with a code, the server's public address must be reachable from phones; `localhost` does not work. Admins can turn it off under Admin > Sign-in.
5. Voice channels keep each person's own voice quality until a bitrate is set.

## [0.18.0] - 2026-12-26

**Themes, sign-in with your own provider, and larger files.** Pick from 33 themes or your own colors on web, desktop and Android, let people sign in through your identity provider, and send files up to about 2 GB.

### ⚠️ Breaking changes / upgrade checklist

- **Back up the database before you update.** There are four database migrations, all quick: (#1721, #1760, #1764, #1768)
  - sign-in with your own provider
  - clip names
  - the 1 GB default upload limit, which changes only servers still on the old 500 MB default
  - theme settings
- **Update the server first.** The desktop and Android apps now need a server on 0.16.0 or newer. With an older server they say that it needs an update. (#1744, #1748)
- **Existing Docker Compose installs: add one line for iPhone notifications.** Under the backend's `environment`, add `VAPID_SUBJECT: ${VAPID_SUBJECT:-https://${HOST}}` and restart. A line in `.env` alone does not reach the backend. You don't need it if `VAPID_SUBJECT`, `PUBLIC_APP_URL` or an https address on the Sign-in page already gives the server a real contact. If you copied `VAPID_SUBJECT=mailto:admin@your-instance.com` from the old sample, replace it. (#1783)
- **Your own reverse proxy:** allow request bodies larger than your "Max file size" (`client_max_body_size` in nginx). With the Helm chart and an ingress class other than nginx, allow 2048 MB, or at least your "Max file size", on `/api/file-upload`. A download paused for longer than your proxy allows is cut. (#1760, #1784)
- **Set "Max file size" above 1024 MB only after everyone's desktop app is updated:** the admin form in 0.17.0 refuses larger values. (#1760)
- **Sign-in with your own provider:** if you go back to 0.17 or older, accounts without a password can't sign in there. During a rolling update, an old backend copy answers with an error if a password is tried for such an account. (#1721)

### Added

#### Themes

- **33 named themes and your own colors** in Settings > Appearance on web, desktop and Android, one choice for dark mode and one for light. Custom colors set your own background and accent, and you can start from a theme. (#1759, #1768, #1782, #1788, #1792)
- **A color picker** beside the color fields on the web. (#1782)
- **New accounts start on Blue Hour, with Fresh Paint for light.** Existing accounts look the same as before. (#1768, #1782)

#### Sign-in

- **Sign in with your own identity provider (OpenID Connect)** on web, desktop and Android. Set it up under Admin > Sign-in. Password sign-in stays on unless an owner turns it off. (#1721)
- **`semaphore-admin`,** a server command to turn password sign-in back on, reset a password or remove a provider connection. (#1721)

#### Files

- **Upload files up to about 2 GB.** The admin sets "Max file size" from 1 MB to 2047 MB. (#1760)
- **Desktop: large downloads show their progress,** can be canceled, and continue after a dropped connection. (#1786)
- **Android: large files download faster,** continue when you leave the app, resume after a lost connection and show progress with Cancel. (#1785)

#### Clips and calls

- **Name your replay clips** when you capture them and rename them in your library (web and desktop). Clip cards show a picture before you press play, you can preview a preset length before capturing, and "Visible on profile" can be switched on right after a capture. (#1764)
- **Web: Grid, Sidebar and Spotlight call layouts,** like the desktop app. A shared screen shows the quality that is arriving (such as "1080p 60"), and Share says how much upload sharing usually uses. (#1767)

#### Messages and apps

- **Slow mode can be set in the web and desktop apps,** and the web app counts down the wait. (#1762, #1765)
- **The desktop app asks before quitting** while files are still uploading. (#1731)

### Changed

- **Attachments of every type share one limit, "Max file size",** now 1 GB by default (was 500 MB for video, less for other types). (#1760)
- **Web: large files download through the browser,** with its progress bar. (#1784)
- **Web: watching a shared screen no longer makes it large by itself.** Click it to make it large. Stop watching moved to the corner of the picture. (#1767)
- **Web: trimming a replay works like the desktop app.** Drag the green and red handles on one timeline (mouse, touch or arrow keys). The dialog also says how much is buffered. (#1779)
- **Replies in a DM's or group's thread are listed under Mentions.** Friends are listed with online people first, and Android can search pending requests and blocked users. (#1749)
- **Desktop and Android: servers older than 0.16.0 are no longer supported.** (#1744)
- **American spelling** throughout the apps and documentation. (#1757)
- **Docs:** LiveKit's built-in TURN server's relay ports need no forwarding. (#1758)
- Internal changes: tests, refactors, groundwork and CI. (#1723, #1729, #1733, #1735, #1736, #1737, #1738, #1740, #1741, #1742, #1750, #1751, #1752, #1753, #1754, #1761, #1763, #1769, #1770, #1771, #1772, #1773, #1776, #1777, #1780, #1781, #1794)

### Fixed

#### All apps

- A message that mentions someone who was deleted now sends, with the name as plain text, and attaching the same file twice no longer fails. A message edited until it has no text is no longer found by its old words. (#1743)
- A retried send in slow mode no longer gets a slow-mode refusal, and a problem after a message is saved no longer shows the sender a failure. (#1745)

#### Web app

- A screen share you pressed Watch on before its sound started is no longer silent, and a short network blip no longer stops what you are watching. (#1775)
- Push notifications on iPhone, iPad and Safari: the server sends a contact Apple accepts, call notifications no longer make Apple switch notifications off, and the test button says why a push failed. (#1783)
- Paused or interrupted file downloads can continue where they stopped, and audio and large pictures recover from an expired session. (#1784)
- The replay trim preview's box is no longer empty for a moment after Refresh. (#1739)

#### Web app on iPhone and iPad

- Tapping a text field no longer zooms the page, and the message box stays above the keyboard if the page is zoomed. (#1790)
- Deafen and per-person volume hold, including above 100%. (#1790)
- The installed app offers to turn notifications on, and says when the app has to be added to the Home Screen first. In Safari, Settings > Notifications shows one install note, and the notifications switch reads off. (#1790)
- In the installed app, saving a clip, a replay or a picture opens the share sheet. (#1790)
- A watched shared screen can be shown full screen, and plays on after you leave full screen. (#1790)
- The microphone is checked again when you return to the app, and starting without a network says you are offline and carries on when the network returns. (#1790)
- A voice room you have not joined has a back button on phones, and voice memos (.m4a) can be attached to messages. (#1790)

#### Desktop app

- Picking a GIF follows slow mode, and a slow-mode wait no longer carries over to other channels. (#1728)
- A picked channel name ending in a non-Latin letter stays a mention when more letters follow it. (#1725)

#### Android app

- Watched cameras and shared screens start faster, and the floating call window no longer opens without a picture. (#1726)
- A watched video no longer stays blank after a short pause. (#1746)
- Calls: the call page is readable at large text sizes, the "Live" mark on small camera tiles and the status in the floating window are no longer cut off, and the camera stays on when Android refuses only the microphone during a restart of the call. (#1722, #1724)
- After Android closes the app in the background, the pins panel, profiles, the member list, DM details, New message and Add friend are open again when you return. (#1724, #1727)
- Back from a thread opened from a search returns to the results. (#1724)
- Replying or sharing while you edit a message no longer loses your changes. (#1728)
- Pictures and videos over 256 MB can be saved, and opening or sharing a file that is too large says why it can't. (#1730, #1732)
- A download that ends early is no longer reported as saved, a dismissed update prompt lets you try the update again, a GIF sent just before you leave the app says if it failed, and the notice for a failed DM thread message opens that thread. (#1730)
- The message box in a thread follows the permission to reply in threads, and your own name in a voice room's list is marked "(you)". (#1732)
- When a member and a group share a name, the one you picked last is mentioned. (#1725)
- A window that changes from wide to phone size no longer opens a channel by itself. (#1747)
- "Create role" in the instance settings no longer sometimes closes again at once. (#1756)

### Upgrade notes

1. **Back up the database.** Then pull the new images (or upgrade the chart). The migrations run with the update.
2. On an existing Docker Compose install, add the `VAPID_SUBJECT` line from the checklist if you need it, and restart.
3. If you run your own proxy or a different ingress class, raise its request body limit as in the checklist.
4. Update the apps after the server: the desktop and Android apps offer the update themselves.
5. If you want uploads over 1024 MB, raise "Max file size" once everyone's desktop app is updated.
6. To use your own sign-in provider, set it up under Admin > Sign-in. Removing someone at the provider does not end their sessions here: ban them here too.
7. Picking a color or intensity in an older app replaces the themes and custom colors saved on the account.

## [0.17.0] - 2026-12-25

**The Android app catches up with the desktop app.** Reading and writing messages, home, the inbox, calls and large tablets all got better. Replay trimming opens almost at once, the desktop and web apps show clearly when a video is loading, and the old Electron desktop app is gone.

### ⚠️ Breaking changes / upgrade checklist

- **Back up the database before you update.** There are no new migrations, but a backup is still your way back. Coming from 0.15 or earlier, follow the 0.16.0 checklist first.
- **The old Electron desktop app is gone.** 0.16.1 was its last version. If yours is older, open it and let it update to 0.16.1 first: that version leads you to the new desktop app. An older copy may only show an update error once this release is out; then [install the new app](https://docs.semaphorechat.app/installation/desktop-app/) yourself. (#1656, #1659)
- **Android: "Notifications on this phone" now turns off this phone only, and starts on after the update,** also if you had notifications off before. Check the switch. (#1703)
- **Semaphore Chat is now licensed under AGPL-3.0 only.** The commercial license offer is gone. (#1666)
- **Update the backend and the replay recorder together.** Trim previews that are open during the update expire. (#1682, #1692)
- **Running several backend replicas?** A clip made while old and new replicas run side by side can fail; make it again. (#1692)
- **Your own proxy in front of `/api`:** if it limits requests, allow bursts on `/api/livekit/replay/preview/snapshot/`, because a video player asks for many small ranges. The bundled nginx is already set up. (#1692)
- **Replay storage without hard links** still works, but opening a trim preview copies the recording and is slow. The backend logs a warning. (#1692)
- **The replay recorder asks for a full picture every 4 seconds instead of 10.** A screen that is mostly still uses more data while it is recorded (about 1.6 instead of 0.6 Mbit/s for still text at 3440x1440). Set `RECORDER_KEYFRAME_SECONDS=10` on the recorder for the old behaviour. (#1683)
- **`ADMIN_DEBUG_PANEL` does nothing now,** and the debug pages are gone. (#1651)
- **API endpoints that no app used are removed.** Check your own scripts. (#1651, #1660)
  - `GET /api` (use `/api/health` for uptime checks) and `GET /api/users`
  - `DELETE /api/file-upload/{id}`
  - `GET /api/direct-messages/{id}/messages` (use `GET /api/messages/group/{id}`)
  - `POST /api/threads/{parentMessageId}/replies` (replies are sent over the socket)
  - `GET /api/read-receipts/unread-count` and `/api/read-receipts/last-read` (use `/api/read-receipts/unread-counts`)
  - `GET /api/storage/my-usage`, and `PATCH /api/storage/settings` (use `PATCH /api/instance/settings`)
  - `GET /api/push/subscriptions`, `DELETE /api/push/subscriptions/{id}` and `POST /api/push/debug/send-test`
  - `GET /api/debug/status` and `POST /api/debug/emit`
  - `GET /api/notifications/debug/subscriptions`, `POST /api/notifications/debug/send-test` and `DELETE /api/notifications/debug/clear-all`
- **No new environment variables.**

### Added

#### Android app

- **Moderate from a call:** open someone's sheet to change their roles, time them out, kick or ban them, as far as your role allows. (#1714)
- **Call options:** mute one stream without muting the person, see who you muted for yourself, and show only people who share a camera or screen. (#1716)
- **Call buttons say why they can't be used,** and push to talk works while you watch a shared screen in fullscreen. (#1715)
- **A call with video stays in a small floating window** when you leave the app, with mute, camera off and leave. (#1719)
- **Reading messages:** tap a quote to go to the original. Messages show when they are pinned, come from an app or were removed by someone, and threads show when the last reply was. Select part of a message, save files and sounds, see pictures in pinned messages and change playback speed. (#1691)
- **Writing messages:** mention suggestions show the right people in direct messages and private channels, slow mode counts down, an edit that couldn't be saved is offered back, and pictures show small before and while they are sent. (#1691)
- **Paste pictures into a message,** and send GIFs and stickers from your keyboard. (#1711)
- **Files keep uploading after you leave the app,** with a progress notification. (#1657)
- **Home and inbox:** voice rooms list who is there and whether they are talking, muted or deafened, the inbox shows which call you are in, you can name a new group and see who in it is online, and your card in Settings opens your profile. (#1685)
- **Large tablets:** members, pins, search and DM details open beside the chat. (#1707)
- **Cameras:** tap one to see it large. The screen stays on while a call shows video. (#1708)
- **Test your mic and camera** in Voice & video settings. Sign-in shows when an invite is waiting. (#1703)
- **Calls say why they ended** (another device, removed, channel closed, access lost), and a voice channel is joined again after the server drops everyone. (#1696, #1709)
- **The join sheet of a voice channel updates while it is open** and shows who is deafened or muted by a moderator. (#1713)
- **More call sounds:** undeafen, camera on and off and a moderator's mute, with a volume setting. (#1671)
- **Offline, new sign-in and unsaved sign-in notices,** and the update row can be closed. (#1689)

#### Desktop app

- **You stay online while using other programs,** and show as idle only when the whole computer is idle or the screen is locked. (#1625)
- **Linux on Wayland: share the same screen or window again** without the system picker, until you quit or sign out. (#1627)
- **A setting to turn off automatic update checks.** (#1702)

#### Web app

- **Position and zoom an avatar, banner or community picture** before uploading it. Still pictures up to 25 MB can be picked. (#1639)
- **Quick reactions** at the top of a message's right-click menu, and webhook messages are marked "APP". (#1637)
- **A clear "Loading" view** over the trim preview and video players. (#1699)

### Changed

- **The replay trim preview opens almost at once,** even for a 10-minute buffer. (#1682, #1692)
- **Trims and clips from new recordings start faster.** (#1683)
- **Desktop: while you are active at your computer, your phone gets no push notifications.** Locking the screen lets them through at once. (#1625)
- **Android: a camera's options are now on a long press.** (#1708)
- **Android: app-wide notices sit above the page** instead of covering it, and the new sign-in warning no longer says it was a desktop app. (#1689)
- **Desktop and Android: errors say what went wrong,** in the same words, and never show a web server's error page. (#1675)
- **Desktop and Android: each server has its own device id.** (#1712)
- **Desktop and Android: pressing Unmute while deafened also undeafens you.** (#1715)
- **Web:** error messages are easier to spot, small buttons are easier to hit on phones and tablets, long device names are readable, and Settings no longer stretches across a wide window. (#1637)
- **The Android app can be updated without a desktop release,** and the other way round: patch releases can ship only the parts that changed. (#1670, #1681, #1686)

### Fixed

#### All apps

- A DM call whose room the server closed now ends, instead of ringing the other person again. (#1706, #1709)
- "Last N minutes" clips no longer lose the newest seconds. (#1692)

#### Web app

- Signing out while the page is refreshing its session stays signed out. (#1687)
- The replay trim shows a spinner and says why a preview failed, and Retry keeps the range you picked. (#1684)
- Keyboard focus no longer jumps out of an open menu when the page behind it finishes changing. (#1693)

#### Desktop app

- Enter right after opening a message's menu no longer sends a reaction. (#1645)
- The mic button works with push to talk, camera and share are shown correctly while a call reconnects, and a microphone that fails to open is shown. (#1710)
- The replay trim and clip players show that they are loading, and show their first picture sooner. (#1694)
- The Windows installer and zip include the licence files. (#1702)

#### Android app

- The app comes back to the same screen after Android closes it in the background, a photo or file you were picking is attached there, and a temporary Android Keystore error no longer signs you out. (#1635)
- Open message menus and questions stay with their message after the app is restored. (#1701)
- Installing an update no longer cuts off a call, and asks first while an upload is running. (#1701)
- Push to talk keeps holding when your finger slides. (#1671)
- Sharing into the running app no longer opens a second copy of it. (#1719)
- A shared screen is shown whole instead of cropped, and unmuting someone or their stream brings back the volume you had set. (#1716)
- Answering from a headset or car right after the ring no longer takes 5 seconds or leaves its buttons without effect. (#1642)
- The call notification keeps Resume while on hold, and leaving a call can no longer leave you shown in the room. (#1636)
- A call that drops while you are still joining says "Couldn't join voice". (#1696)
- Deleted accounts are named, and posts from different integrations no longer run together. (#1669)

#### Development

- The web app no longer carries any Electron code. (#1674, #1680)
- License, code signing policy, privacy statement, uninstall steps, third-party notices and Windows install help in the docs. (#1667, #1697)
- Changelogs for 0.16.0 and 0.16.1, and a design guide fix. (#1647, #1652, #1663)
- Faster CI. (#1648, #1658, #1665, #1679)
- Internal clean-up. (#1633, #1651, #1653, #1662, #1688, #1704, #1705)
- Tests. (#1643, #1649, #1655, #1664, #1677, #1695, #1698, #1700, #1718)

### Upgrade notes

1. **Back up the database.** Then pull the new images (or upgrade the chart), the backend and the replay recorder at the same time.
2. Using the old Electron app? Open it now and let it reach 0.16.1, then follow its notice. It can take over your server address and some settings; you sign in again. If it only shows an update error, download the new app from the [desktop app page](https://docs.semaphorechat.app/installation/desktop-app/).
3. Update the apps: the desktop and Android apps offer the update themselves.
4. Android users: check "Notifications on this phone" in Settings if you want notifications off.
5. If a trim preview says it expired, open it again. If a clip failed during the update, make it again.
6. If you run your own proxy, set the request limit for trim previews as in the checklist.
7. Optional: set `RECORDER_KEYFRAME_SECONDS=10` if recording uses too much data, and remove `ADMIN_DEBUG_PANEL` from your environment.

## [0.16.1] - 2026-12-24

**The last version of the old Electron desktop app.** On Windows it now tells you about the new desktop app that replaces it, as it already did on Linux. The server, the web app, the new desktop app and the Android app are the same as in 0.16.0.

### ⚠️ Breaking changes / upgrade checklist

- **No migrations and no new environment variables.** Coming from 0.15 or earlier, follow the 0.16.0 checklist first.
- **This is the last release of the old Electron app.** Later releases don't include it, and it gets no more fixes or security updates. (#1661)

### Changed

- **The old Electron app offers the new desktop app on Windows too,** with the download and the steps to switch. (#1661)

### Fixed

- The old Electron app doesn't show an update error when a later release has no version of it. (#1661)

### Upgrade notes

1. Installed copies of the old app update themselves. Then follow its notice to install the new app, which can take over your server address and some settings. You sign in again.
2. Already on 0.16.0? You can leave the server and the other apps as they are: nothing in them changes.

## [0.16.0] - 2026-12-24

The **native desktop app now does everything the old Electron app and the web app do, and the web app has only the new design.** Roles get name colours and their own groups in the member list, moderators can remove someone from a call, and unread badges, reconnecting and screen sharing are more reliable. The Android app no longer shares your phone's screen.

### ⚠️ Breaking changes / upgrade checklist

- **Back up the database and your uploads before you update** (the uploads folder, or your S3 bucket).
- **Two small migrations** run with the normal `prisma migrate deploy`:
  - `20261222200000_add_role_colour_and_hoist` adds a role's colour and "show separately" setting. Existing community roles, except the default Member role, start out shown separately, so member lists look as before. (#1525)
  - `20261222200100_user_roles_community_role_index` adds an index on role holders. (#1525)
- **Message uploads that were never attached to a message are deleted after 7 days,** from the first night on, at most 500 a day, oldest first. **There is no undo.** (#1608)
- **The old web design is gone, and so is the switch back to it.** Everyone gets the new design, including people who had switched back. (#1606, #1613)
- **The Electron desktop app is now built from a frozen branch and gets fixes only.** It keeps the old design. (#1572, #1604)
- **The Android app no longer offers sharing your phone's screen.** Watching other people's shares stays. (#1591)
- **Update the server before the apps.** Role colours, moderator actions in calls and notification settings that follow you need this server.
- **No new environment variables.** Coming from 0.14 or earlier, follow the 0.15.0 checklist first.

### Upgrade notes

1. **Back up the database and your uploads.** Migrations are not reverted if you go back to an older version, and deleted uploads only come back from your backup.
2. Pull the new images (or upgrade the chart) and run the migrations; the Compose and Helm setups do this at start.
3. If the index migration (`20261222200100`) is interrupted or fails, follow the commands at the top of its `migration.sql`, then run the migrations again.
4. Old uploads need no action: the server removes them by itself, a few each day. If you want to keep any, save them from your backup.
5. Tell your users that the switch to the old web design is gone.
6. If you use the Electron app, consider moving to the native desktop app; see the download page in the docs. New features arrive there.
7. Tell Android users who shared their phone's screen that they need the desktop or web app for that.
8. Optional: profile pictures and banners replaced before this release are still stored. The `orphaned-files` script lists them, and deletes them when you ask it to; see [Orphaned files](https://docs.semaphorechat.app/operations/orphaned-files/). (#1547)
9. Once the server runs the new version, update the apps: the native desktop and Android apps and the Electron app offer the update themselves.

### Added

#### Web app

- **Alt+Up and Alt+Down move between DM conversations** (with Shift, between unread ones). (#1615)
- **Right-click or long-press a community icon** for Mark as read, Invite people, Community settings and Leave community. "Keyboard shortcuts" is in the account menu. (#1615)
- **Roles can have a name colour and their own group in the member list.** Names are adjusted so they stay readable on your theme. (#1525, #1534, #1536)
- **"New messages since" bar:** says how many messages are new and since when, jumps to the first one and marks the conversation read. The New divider stays put. (#1560)
- **Remove someone from a voice call** without removing them from the community. (#1554)

#### Desktop app

- **Role colours and member groups,** also in the role editor. (#1542, #1552)
- **"New messages since" bar** in channels and DMs. (#1564)
- **Remove from call** for moderators. (#1554)
- **Soundboard:** plays sounds itself (so deafen and your volume apply), shows who is playing, has its own volume, "Mute soundboard" per person and a Stop button. (#1535, #1538)
- **Video:** playback speed, full screen, and full screen for clips in My Clip Library. (#1582, #1595)
- **Calls:** faces on tiles you are not watching, the call view works from the keyboard, and "Copy link" when you are alone in a voice channel. (#1581)
- **Recently used emoji** in the picker. (#1558)
- **Home button,** "Open community" in Admin, invite totals, filters and exact expiry dates, and "Copy command" for .deb and .rpm updates. (#1584)
- Ctrl+Shift+Z to redo, and spell checking follows your system language. (#1582)

#### Android app

- **Role colours and member groups,** also in the role editor. (#1542, #1552)
- **Channel permissions per role,** including who can see a private channel. (#1532)
- **Mark a whole community as read,** and its notification settings, from the community menu. (#1526)
- **Soundboard:** plays sounds itself (also while you are muted), shows which sound a person is playing and can mute one person's soundboard. (#1546)
- **Muted channels are dimmed.** (#1559)

### Changed

- **The new design is the only web design;** the old one's code is deleted. (#1606, #1613)
- **Deleting a community asks you to type its name,** the same way everywhere, also in instance admin. (#1568, #1607)
- **Voice menus only offer moderator actions on people you may moderate.** (#1554)
- **Changing notification settings on one device updates your other devices** at once. (#1565)
- **Desktop: a thread beside its channel is wider,** a narrow message box puts the text above its buttons, and Settings > Desktop App explains that the app is signed in to one server at a time. (#1605)
- **Android: other people's screen shares are easier to find,** with a Live mark, who is live in the call's status, and moving between shares. (#1591)
- **Desktop and Android mark a community read in one request.** (#1526)
- **Replacing or clearing your avatar or banner deletes the old picture,** and old replay snapshots are removed sooner. (#1547, #1551)
- **API:** appearance settings no longer include `newDesign`, and it is ignored if sent. Nothing to do when upgrading. (#1611)

### Fixed

#### Server

- **Members can leave a private channel.** (#1616)
- Saving a role no longer fails over "Upload files" or "Delete files". Those two entries did nothing and are gone. (#1617)
- The list of direct messages no longer opens slower as conversations get longer. (#1617)
- **Unread badges and notifications no longer stick** after you have read or written in a channel, or after a message is deleted or removed. Removed messages and your own no longer count as unread. (#1608)
- Retrying a failed attachment works again after a week. (#1608)
- Unused message uploads no longer count against your storage quota. (#1608)

#### Web app

- Leaving a voice room while it loaded no longer shows the room again for a moment. (#1612)
- Pictures, avatars and files on screen keep their link after you scroll past many others. (#1612)
- **A screen share in a voice room loads at full quality.** (#1589)
- **Small screen shares** (under 960 pixels wide) from the web and desktop apps reach viewers whose browser can't play H.264. (#1543)
- Downloading a clip or replay, and uploading a picture, emoji or sound, no longer fails when your sign-in has just expired. (#1548)
- On a tablet, a thread opened from a link closes on the first press of Close. (#1600)
- The channel permission editor's text reads correctly when one role keeps its permissions. (#1543)

#### Desktop app

- **Your camera and screen share no longer show as on when they aren't being sent,** share sound keeps working after a reconnect, and the call bar says why one stopped. (#1544, #1557)
- **Small screen shares reach viewers without H.264.** (#1543)
- **Settings that can't be saved are reported and tried again,** a microphone or speakers that fail to reopen are retried, and others see your deafen state correctly. (#1602)
- **Linux: calls no longer offer Docker or virtual machine network addresses,** which could make the connection keep switching routes. (#1518)
- A refused server mute says why, and keys keep working in the voice menu. (#1554)
- A long clip name no longer runs off its preview. (#1595)
- **A screen share or camera started right after joining a call no longer stays invisible to others.** (#1631)
- Leaving a call is more reliable. (#1630)

#### Desktop and Android apps

- **Catching up after a reconnect is far more reliable:** it tries again if it fails, messages you sent no longer stay marked as failed, and after a long time offline a chat opens at the first unread message instead of marking everything read. (#1592, #1609)
- No more disappearing messages after a reconnect when your own message arrived late, and "jump to present" shows when messages after a long gap can't be loaded. (#1609)
- An unread badge no longer stays on the chat you are reading, and messages you never saw are no longer marked as read after two long gaps. (#1618)
- Retrying a file that uploaded but didn't attach only attaches it, and a failed file keeps its Retry button. (#1618)
- Signing in again is no longer affected by requests from before you signed out. (#1618)
- Rejoining a call at once after leaving keeps you in its list of people. (#1618)
- A message sent just as the app connected or reconnected is no longer missed until the next reload. Also on the web. (#1640)
- **A call that ends while it is still connecting can no longer crash the app.** (#1624)
- Push to talk and the soundboard behave correctly after a moderator's mute is lifted. (#1628)
- "Used up" invites are worded the same, and large counts read "1M" rather than "1.0M". (#1628)
- Replies to a webhook's post show the webhook's name in the quote, and "Remove timeout" is no longer offered on a higher role's timeout. Also on the web. (#1629)
- A long name in a reply quote no longer pushes the quoted words off the line on the web. (#1629)
- **Group DMs made or changed elsewhere show up at once,** and so does being given or losing an instance role. (#1562, #1577)
- A server or proxy that ignores `Range` no longer makes files download over and over. (#1563)

#### Android app

- A dropped call rejoins as soon as the network changes or the phone wakes. (#1628)
- Server and network errors no longer show as raw text or a proxy's error page. (#1628)
- A DM call answered as the app opens no longer runs without its call service. (#1632)
- **Unmuting just before a quick reconnect no longer leaves the mic shown on while nobody hears you.** Mute and deafen also take effect at once during a reconnect. (#1540)
- Answering early from a headset no longer closes the call, and a call that fails to join is cleared properly. (#1580)
- On a tablet, the chat side no longer stays empty when a channel closes just as it opens. (#1593)

#### Development

- The web build no longer carries the old design; tests, stories, screenshots and docs use the new one. (#1589, #1596, #1598)
- Releases can build the Electron app from its own branch. (#1572, #1604)
- The download pages point at the native apps first. (#1553, #1569)
- Changelogs for 0.15.0 and 0.15.1. (#1541, #1561, #1599)
- Tests, the native API contract and internal tidy-ups. (#1533, #1567, #1573, #1610, #1619)
- Android device tests and the LiveKit patch check are stricter. (#1620)
- LiveKit server 1.14.1 and the Android fix for joining a call unheard already shipped in 0.15.0. (#1531, #1555)
- Dependency updates for the recorder. (#1142, #1405)

## [0.15.1] - 2026-12-23

A bug-fix release: alerts and calls you could miss, people shown in voice channels they had left, and a dozen faults in the web app's new design. No migrations, no new environment variables, no new features.

### ⚠️ Breaking changes / upgrade checklist

- **No migrations and no new environment variables.** Coming from 0.14 or earlier, follow the 0.15.0 checklist first.
- **Update the server before the apps.** Several fixes are on the server: thread and clip notifications, calls that ring again after a crash, and voice channels that no longer show people who left.

### Fixed

#### Messages and notifications

- **Direct messages alert you again in the new web design,** and the conversation you are looking at no longer alerts or shows an unread badge in either design. Alerts still arrive when the window is not focused. (#1579)
- **Mentions in thread replies notify you,** and you are told when a thread starts on your message. A muted channel no longer notifies you about its threads, and a thread no longer notifies you about replies from someone you blocked. (#1578)
- **A replay clip posted to a channel or DM sends notifications,** and no longer counts as unread for whoever posted it. (#1578)
- **Reading a channel or DM no longer marks its thread notifications as read.** (#1578)
- Attaching a file to a message that was deleted meanwhile no longer gives a server error. (#1578)

#### Calls and voice channels

- **A DM call rings again after an earlier call that ended uncleanly,** for example after a crash, once 90 seconds have passed. (#1583)
- **A voice channel no longer keeps showing someone who has left,** also after their computer wakes from sleep. Someone whose connection was lost shows as offline without a reload. (#1583)
- Leaving one voice channel no longer stops a replay recording in another. (#1583)
- A late "call cancelled" push no longer ends a newer call from the same person. (#1571)

#### Web app

- **Accepting an update no longer reloads a tab that is in a call,** and an open tab notices new versions. (#1579)
- **The thread panel's message box has room to write in.** Beside a channel it was a few letters wide. (#1588)
- **Conversations whose newest messages fit the window load their history,** and a failed scroll-back no longer replaces the conversation with an error. (#1587)
- Jumping to an older message stays there, and jumping to a deleted one says so. (#1587)
- Files added to thread replies, and edits or reactions made after jumping to an older message, show without a reload. (#1587)
- Closing the browser tab during an upload asks first, signing out no longer leaves messages waiting for files, and Remove on an upload is offered only where it works. (#1587)
- The "is calling" desktop notification goes away when the call stops ringing. (#1587)
- Rooms show who a moderator has muted, including people muted before you joined. (#1579)
- A camera or screen share that cannot start says why, and screen sharing works more reliably in Safari and Firefox. (#1579)
- No unread flash when you return to the tab, and the app backs off when the server keeps dropping the connection. (#1579)

#### Android app

- **Answering a call that has already ended no longer calls the other person back.** (#1594)
- **A call that loses its connection ends** after about 4 minutes of failed attempts, or 10 minutes with no network, with a Retry button. It used to try for ever. (#1594)
- An Answer tapped with no network joins only within 30 seconds; after that it just opens the conversation. (#1594)
- Leaving a call while it connects no longer shows an error. (#1594)
- Fixed a ring that could keep ringing after it was over, a call bar that could stay after a call, and a notification button that could leave the call service running. (#1594)

#### For developers

- The backend and browser tests in CI use one pinned ffmpeg instead of installing it each time. (#1585)

### Upgrade notes

1. Take a database backup, as always. Nothing is migrated.
2. Pull the new images (or upgrade the chart).
3. Update the apps: the native desktop and Android apps and the Electron app offer the update themselves.

## [0.15.0] - 2026-12-23

The **new web design is now the default** for everyone, with a switch back to the old one for this release. The web app gains much of what the new design was missing (channel permissions per role, moderation menus, replay clips) and is far better at catching up after a dropped connection. Roles can now open or close single channels, friend requests notify you, and soundboard sounds are played by each app. The native desktop app (still a **preview**) and the Android app (still an **alpha**) get many fixes and more of what the other apps do; the Electron app keeps the old design.

### ⚠️ Breaking changes / upgrade checklist

- **Back up the database before you upgrade.** Five migrations run with the normal `prisma migrate deploy`:
  - `20261221120000_remove_roles_without_membership` **deletes** community roles held by people who are not members of that community. If such a role was a community's only admin, the instance owner must appoint a new one. (#1455)
  - `20261222073205_push_subscription_session` adds `PushSubscription.sessionId`. (#1457)
  - `20261222090000_add_friend_request_notifications` adds the friend request notification setting, on by default. (#1462)
  - `20261222120000_add_message_attachment_file_index` adds an index on message attachments. (#1466)
  - `20261222150000_new_design_default_on` makes the new design the default and **turns it on for every existing account, including anyone who had turned it off.** (#1516)
- **If you run your own proxy in front, check how it handles uploads.** Allow 512 MB and slow request bodies on `/api/file-upload`, and turn request buffering off there. Traefik cuts requests after 60 seconds by default. See "Large uploads behind your own proxy" in [Docker Compose](https://docs.semaphorechat.app/installation/docker-compose/). (#1471)
- **Helm:** the default ingress `proxy-body-size` is now `512m` (was `100m`), so raise it yourself if you override it. With ingress-nginx the chart adds a second Ingress, `<fullname>-upload`. (#1430, #1471)
- **The "View soundboard sounds" permission is now "Use soundboard"** and decides who may play sounds; playing also needs Speak. Check your roles. (#1484)
- **A private channel can now be opened to roles, and people who get in this way can read its earlier messages.** (#1501)
- **Push notifications now end with the session that turned them on.** Signing out, revoking a session, a password change or a ban ends them. Subscriptions from before this release get a session the next time the app is opened; revoking any one session before then drops them, and those devices subscribe again when next opened. (#1457)
- **Deleting messages, channels, communities or accounts now removes their files too.** (#1466)
- **No new environment variables.**
- **If you run your own LiveKit server, upgrade it to v1.14.1** ([release notes](https://github.com/livekit/livekit/releases/tag/v1.14.1)); 1.14.0 is a LiveKit security release. Upgrading Semaphore Chat does not do this for you. LiveKit 1.13 keeps working. Do it after this release is running and the native desktop apps have updated: with LiveKit 1.14, a small screen share (under 960 pixels wide) from native desktop 0.14.1 or older stays blank for viewers whose browser can't play H.264. (#1531)
- **Update the server before the apps.** Soundboard events, friend request alerts, the server's per-type upload limits and "Mark all as read" in one step need this server.

### Upgrade notes

1. Take a database backup. Migrations are not reverted when you go back to an older version, and the deleted role rows only come back from the backup.
2. To see which roles the upgrade will delete, run this on the database first. It changes nothing; `is_admin_role` marks roles that can delete the community:
   ```sql
   select c.name community, r.name role, u.username,
          'DELETE_COMMUNITY' = any(r.actions) as is_admin_role
   from "UserRoles" ur
   join "Role" r on r.id = ur."roleId"
   join "Community" c on c.id = ur."communityId"
   join "User" u on u.id = ur."userId"
   where ur."communityId" is not null and ur."isInstanceRole" = false
     and not exists (select 1 from "Membership" m
       where m."userId" = ur."userId" and m."communityId" = ur."communityId")
   order by 1, 2, 3;
   ```
3. Pull the new images (or upgrade the chart) and run the migrations; the Compose and Helm setups do this at start.
4. Check your proxy or ingress settings for uploads, your roles' "Use soundboard" permission, and that every community still has an admin.
5. Tell your users that the web app looks different. **Settings > Appearance** switches back to the old design until the next release, which removes it.
6. During a rolling upgrade, an old backend can still create settings with the new design off for an account that has none; those users can turn it on in Settings.
7. Drafts saved in the web app before this release are dropped once, on the first load. (#1452)
8. Last, with LiveKit from the Compose file, set the image to `livekit/livekit-server:v1.14.1` and restart it when nobody is in a call.
9. Optional: messages deleted before this release may have left their files behind. The `orphaned-files` script lists them, and deletes them when you ask it to; see [Orphaned files](https://docs.semaphorechat.app/operations/orphaned-files/). (#1466)

### Security

- **Push notifications are tied to their session** (see the checklist), and checking your current password is rate limited. (#1457)
- **Dependencies:** `es-toolkit` 1.54, and `parse5` 8.1.1 (used only in tests and the story sandbox), for security alerts. (#1510, #1458, #1460)
- **The Electron desktop app moves to Electron 44.13.3 and the server images to Node.js 24.24,** for upstream security fixes. (#1529)
- **The LiveKit server in the Compose files and docs is now v1.14.1.** (#1531)

### Added

#### Web app

- **Roles can allow or deny seeing a single channel,** and channel settings have permissions per role (allow, inherit or deny), in the new design. (#1495, #1486, #1492, #1501)
- **Moderation from the member list and voice rooms:** right-click or long-press someone to view their profile, message them, or kick, time out or ban them with a reason and a length. Phones also get an Instance admin link. (#1509)
- **Right-click or long-press a channel** to mark it as read or change its notifications; muted channels are dimmed. (#1456)
- **Mark all as read** for a whole community, in the web and Electron apps. (#1485)
- **Replays in the new design:** capture one from the call controls, find your clips under Settings > Clips, and see public clips on profiles. (#1512)
- **"Seen by"** under your latest direct or group message, and mark as read or dismiss a single mention from the inbox (new design). (#1514)
- **Soundboard volume, per-person "Mute soundboard",** a Stop button for your own sound, and a badge showing who is playing what, in the web and Electron apps. (#1493)
- **A notification for incoming friend requests,** with a switch to turn it off (web and Electron). (#1478)
- **Get the app:** the web app offers the desktop app on Windows and Linux and the Android app on Android, and lists the downloads in settings. Each release has download links that never change. (#1496)
- **Icon buttons say what they do when you hover them,** in both designs. (#1437, #1439)

#### Electron desktop app

- **On Linux, a notice offers the new native desktop app** and says how to remove the old one once you have signed in. The native app picks up your server address, volumes and voice settings on its first start. (#1503, #1450)

#### Native desktop app

- **Channel permissions per role:** choose which roles can see a private channel, and allow or deny single permissions in one channel. The Private switch is now on the channel's Permissions tab. (#1520)
- **Navigation and chat:** Mark all as read and notification settings from the community menu, right-click a channel, dimmed muted channels, community banners, the full date on hover, why a message failed to send (with Retry), when a thread's last reply was, and Shift+Insert, Ctrl+Insert and Shift+Delete. (#1428)
- **Calls:** more call sounds, moderator mutes told apart from self-mutes, a green ring while you are heard, a dot while replay records, and rejoining the call you were in after a crash or restart. (#1428)
- **Zoom** from 50 to 200 % with Ctrl +, Ctrl - and Ctrl 0, or in Settings > Appearance. (#1491)
- **A notification for incoming friend requests,** with its own switch; the badge counts pending requests. (#1498)
- **Every icon-only button says what it does on hover.** (#1454)

#### Android app

- **Notifications for incoming friend requests,** with Accept and Decline, and a "Friend requests" switch. (#1513)
- **Rotating or folding no longer restarts the screen.** (#1431)

#### Server (all apps)

- **Friend request notifications,** over the socket and by push. (#1462)
- **Soundboard sounds as events** that each app plays itself. (#1484)
- **The server publishes its size limit per file type,** and the web, Electron and native apps refuse a file over it before uploading. (#1430, #1483)
- **One request each to mark a community read** and to read all your channel notification levels. (#1444)
- **A list of who can see a channel** (API). (#1464)
- **An `orphaned-files` script** lists stored files that nothing in the database names. (#1466)

### Changed

- **The new design is the default on the web,** including the sign-in pages, and the "Try the new design?" banner is gone. You can switch back in Settings > Appearance; the old design will be removed in the next release. The Electron app is unchanged. (#1516)
- **Every page has the new look when the new design is on,** including old links to home, profiles and community settings. (#1505)
- **Editing a channel's permissions only needs the permissions you actually change.** (#1486)
- **Privacy and permissions are saved together,** the dialog says who will see the channel before a save hides or opens it, and "Mods only: coming soon" is gone (new design). (#1501)
- **Soundboard sounds are played by each app** instead of being sent as audio; older apps and servers keep working. (#1484, #1493)
- **Web pages load a little faster the first time.** (#1496)
- **Native desktop: large uploads are no longer held in memory.** Android sends large attachments from disk, with progress and Cancel. (#1483, #1497)

### Fixed

#### Server

- **Two admins editing the same role or channel's permissions no longer overwrite each other,** in the web, Electron, native desktop and Android apps. (#1432, #1461, #1499)
- **Bans, joins, role changes and community deletion behave correctly when they happen at the same time,** and an expired temporary ban can be replaced. (#1455)
- **Deleting a busy channel no longer slows the server down.** (#1466)
- **Large uploads on slow connections no longer fail after 5 minutes,** and an expired sign-in is refused before the file is sent. (#1471)
- **Files with Cyrillic, Japanese, emoji or other non-Latin names open and download again.** (#1451)
- **A refused upload no longer leaves its temporary file behind.** (#1527)
- **Community admins can add members again,** and pinning at the same moment no longer sends updates twice. (#1438)
- **Replay:** a long screen share no longer fills the disk, and fixes for leftover files, clips that couldn't be posted and two starts at once. (#1459, #1465)
- **Member lists no longer end early** when someone leaves while they load, and the instance owner keeps getting live messages in a private channel. (#1464)

#### Web and Electron apps

- **After a dropped connection, missed messages and thread replies are filled in,** deleted ones disappear, and channel, DM, friend, role and member lists are refreshed. (#1449, #1477, #1480)
- **The chat no longer throws you back to the newest message** while you scroll up. (#1489)
- **One notification per message,** clicking it opens the right conversation, and your desktop notification, sound and Do Not Disturb settings are followed. (#1488, #1490)
- **Calls:** you can get back in after the media connection fails, a notice says when a reconnect left your microphone off, and it stays off after a reload or Retry if it was off before. (#1470, #1448)
- **Voice:** fixes for push-to-talk when switching to voice activity, soundboard clips during a reconnect, a microphone that can't be opened and the mic level meter. (#1436)
- **Messages:** editing keeps channel and group mentions, DM mentions reach people, a double Enter sends once, a failed reply keeps its target, and search results in threads open the thread. (#1434)
- **Push notifications come back after you sign in again,** drafts survive an expired session, and switching accounts tidies up properly. (#1452)
- **Member lists and @mention suggestions of restricted channels** list the people who can see them (new design). (#1501)
- **When someone else saves a channel's permissions while you edit them,** your changes go on top of theirs instead of replacing them (new design). (#1521)
- **New design:** leaving or deleting a community on a phone or tablet no longer leaves the old screen showing, dismissing a mention updates your other tabs, and Custom Trim works (in the old design too). (#1505, #1514, #1512)
- **Opening the home page or a community again while it was still loading** no longer leaves a blank page (new design). (#1530)
- **Phones, old design:** member and role buttons in community settings no longer run off the screen. (#1463)

#### Native desktop app

- **Starting a screen share or camera no longer freezes the video you are watching.** (#1524)
- **Your own screen share is sharp when you view it large.** (#1435)
- **The member list and @mention suggestions of a restricted channel** show only people who can see it, and two admins editing one channel's permissions keep both changes. (#1520)
- **Mute and deafen stay as you set them** when you join, switch or rejoin a call; cancelling and rejoining no longer throws you out; a retried call keeps push-to-talk working (also on Android). (#1494)
- **Conversations open at the first unread message** and keep your place, messages are marked read only once on screen, and none go missing while reconnecting (also on Android). (#1504)
- **Switching accounts shows the right connection state** (also on Android), messages read while reconnecting are marked read, and failed pictures are tried again. (#1468)
- **Uploads:** no more stopping after 10 minutes, an unresponsive drive ends with an error, and the progress bar no longer jumps. (#1483)
- **Windows: the installer no longer shares the old app's folder,** so updating the old app can't remove the new one. (#1446)
- **Linux: `semaphore://` links follow you from the old desktop app.** (#1506)

#### Android app

- **Joining a call no longer sometimes leaves you unheard.** Your microphone, camera and screen share could reach nobody for the whole call while the app showed the mic on; only leaving and joining again helped. (#1555)
- **Chats you leave while they load no longer come back empty** ("No messages yet"), or stop counting as open while you read them. (#1523)
- **Mic, camera and screen share come back as you left them** after a dropped connection. (#1467)
- **Notifications and calls:** Reply and Mark as read work after a failed start, push stays on after a storage error, and incoming calls ring and clear correctly. (#1469)
- **Settings pages no longer stay on "loading"** when two updates arrive at almost the same time. (#1427)
- **Do Not Disturb keeps its time zone, and password reset links always open with their details.** (#1433)
- **Attachments:** an error is no longer cleared before you see it, sharing a large file right after launch works, and file names keep their leading dot. (#1497)
- **The role editor no longer stays "unsaved"** after saving. (#1499)

#### Development

- Tests and docs: flaky and out-of-date tests fixed, and the 0.14.1 changelog. (#1472, #1511, #1517, #1508, #1528)
- The release page and README put the native apps first. (#1553)

## [0.14.1] - 2026-12-22

A fix for the native apps. The server, the web app and the old desktop app work the same as in 0.14.0, and there are no migrations.

### Security

- **mysql2 updated to 3.27** for a security alert ([#1453](https://github.com/semaphore-chat/semaphore-chat/pull/1453)). It comes with the Prisma command-line tool in the server image; Semaphore Chat uses PostgreSQL and never connects to MySQL.

### Fixed

- **Native desktop and Android: sending pictures and files works.** Every upload from a native app failed after the server had already stored the file, because the app could not read the server's reply. This hit attachments in direct messages and channels, and profile pictures, custom emoji and sounds, in every native release so far ([#1507](https://github.com/semaphore-chat/semaphore-chat/pull/1507)).

### Upgrade notes

- **Update the native app; the server can stay on 0.14.0.** The Linux AppImage and the Android app update themselves; for the .deb, .rpm and Windows versions, install the new one.
- Coming from 0.13.x, follow the 0.14.0 checklist and upgrade notes below.

## [0.14.0] - 2026-12-21

The native clients are still a **preview** next to the Electron app, which stays the supported desktop client; expect rough edges. Most of this release is the native desktop app, which is where new work goes, and a long run of Android work: the **native Android app is an alpha**, and it now covers most of what the desktop app does. On the server, replay is simpler and needs a new setup (read the checklist first), and the server now tells every app when someone is idle.

### ⚠️ Breaking changes / upgrade checklist

- **Back up the database before you upgrade.** Two migrations run: `20261207120000_replay_h264_only` drops the `EgressSession.recording` column (it cannot be undone) and changes the default codecs of new replay chunks, and `20261220180657_add_user_last_active_at` adds `User.lastActiveAt` and fills it from each user's newest session. Both run with the normal `prisma migrate deploy`, and neither needs downtime beyond the restart. (#1140, #1372)
- **Replay is recorder-only and H.264-only; the replay worker and LiveKit Egress replay are gone, so set up the recorder or replay stays off.** Replay records through the replay recorder and copies H.264 chunks; nothing is transcoded anywhere. A share in another codec is refused with HTTP 422 `REPLAY_UNSUPPORTED_CODEC`, and the web and native apps say why. What to do: (#1140)
  - **Docker Compose:** the `livekit-egress` service is no longer needed (remove it, and `egress-init`). Add the `recorder` service (`ghcr.io/semaphore-chat/semaphore-chat-recorder`, see [Docker Compose](https://docs.semaphorechat.app/installation/docker-compose/)) and mount the shared volume in the backend and the recorder. The volume is now called `replay-data`: rename `egress-data` in your file, or point `replay-data` at the old volume's data. Old segments in `egress-data` are not used; delete the volume when you no longer need it. `docker-compose.override.yml.example` (the egress bind-mount example) is removed.
  - **Helm:** the chart still ships replay off. Enable `recorder.enabled` and `replayStorage.enabled` together, with a storage class that supports `ReadWriteMany` (or `replayStorage.nfs`); without both, replay is unavailable. Remove these values, which the chart no longer reads: `replay.recording`, `replay.encoder`, `replay.encoderDevice`, `replay.hwQuality`, `replay.encoderFallback`, `replay.x264`, every `replayWorker.*` value, `recorder.h264`, `networkPolicy.extraReplayWorkerFrom` and `networkPolicy.replayWorkerEgress`. Delete any `replay-worker` Deployment still running, and stop using `values-examples/replay-passthrough.yaml` (removed).
  - **Environment variables:** remove these; nothing reads them any more: `REPLAY_EGRESS_OUTPUT_PATH`, `REPLAY_SEGMENT_CLEANUP_AGE_MINUTES`, `REPLAY_RECORDING`, `REPLAY_ENCODER`, `REPLAY_ENCODER_DEVICE`, `REPLAY_HW_QUALITY`, `REPLAY_ENCODER_FALLBACK`, `REPLAY_X264_PRESET`, `REPLAY_X264_CRF`, `REPLAY_CLIP_WORKER_CONCURRENCY` and `RECORDER_H264`. `REPLAY_SEGMENTS_PATH` and `REPLAY_CHUNK_SECONDS` stay.
  - **Images:** `semaphore-chat-replay-worker` is no longer published. Nothing needs LiveKit Egress for replay any more, and replay now also works with LiveKit Cloud.
- **Messages are limited to 4000 characters.** The server refuses a new message, an edit, a thread reply or a webhook post whose text is longer than 4000 characters (counted in Unicode code points, so an emoji counts as one), with a 400 "Message is too long (max 4000 characters)" and the error code `MESSAGE_TOO_LONG`. A message may carry at most 1000 spans, and a special mention may only name `here` or `channel`; anything else is a 400. Existing longer messages stay readable; editing one must bring it under the limit. Webhooks were already capped at 4000 UTF-16 units and are now counted the same way. The public instance settings carry `maxMessageLength`, so apps can show a counter. If you have scripts, bots or webhooks that post long text, split it. (#1215, #1230, #1242)
- **A private `general` channel no longer gets new members.** New members are put on `general`'s list only while it is public. People already on the list stay. If your `general` is private and new members should see it, add them under Private Channels or make it public. (#1371)
- **Update the server before the apps.** The idle status, the "reading on one device clears the notification on another" behaviour, the banned and deleted sign-in messages and the member and call details the new apps show need this server; older apps ignore the new fields and keep working. (#1379, #1367, #1373)

### Upgrade notes

1. Take a database backup (and, with Compose, keep a copy of your compose file). To go back to 0.13.4 after the migrations have run, restore that backup: 0.13.4 expects a column this release drops.
2. Pull the new images and run the migrations (`prisma migrate deploy`; the Compose and Helm setups do this at start). Expect both migrations in the log.
3. Replay: follow the Docker Compose or Helm steps in the checklist above (recorder service, `replay-data` volume, or `recorder.enabled` with `replayStorage.enabled`), then remove the old values and environment variables. Check that starting a replay buffer works: it answers 503 while no recorder runs. Chunks recorded before this release as VP8 keep their stored values; new chunks are H.264/AAC.
4. If your `general` channel is private, decide who should be on it (see the checklist).
5. Optional: `PRESENCE_IDLE_GRACE_MS` sets how long every device must be idle before someone shows as away (default five minutes). Admins now see "last seen" for each user in the native admin list.
6. Releases of the desktop apps before this one cap uploads at 10 MB (see Fixed); update them to use the server's limit.

### Security

- **The notifications list follows channel access.** (#1218)
- **The replay recorder's `golang.org/x/net` is 0.64.0** for CVE-2026-97044 and CVE-2026-97047. (#1340)
- **Network addresses are redacted from the native apps' logs and voice diagnostics report,** which also carries no room ids. (#1223, #1286)
- **Dependencies:** `tar` 8, `semver` 7.8.6 and `minimatch` 11.0.10 are forced through pnpm overrides. (#1382)

### Added

#### Native desktop app

- **Idle people show as away** (the amber dot and "Idle") in the members list, DMs, Friends and the user card, and still count as online. (#1385, #1384, #1390)
- **Sign-in says why it failed and keeps trying to reach your server.** A wrong password, too many tries, no connection, a connection that isn't secure, a banned account or a server problem each have their own message, and a session that ends says why: banned, deleted, password changed, signed out from another device. At start the app retries with a growing wait (up to a minute) and at once when the network returns or the computer wakes. Enter submits every sign-in form, downloads start in your Downloads folder and say when they are saved, the account menu has keyboard shortcuts, and the first start after a crash offers the report folder (nothing is sent). (#1375, #1373, #1376)
- **Change server asks first.** The dialog tests the new address before it signs you out, can be cancelled until then, lets you name the server, and the name is kept over a restart. (#1375)
- **The call view can show only the people sharing, your own share is a normal tile,** and it remembers your layout (Grid, Sidebar or Spotlight) and that switch across restarts. Watching someone from the channel list, a small picture or the floating card opens your chosen layout instead of one stream alone. (#1345)
- **The floating call card shrinks to a small pill** with the stream's name and a mark when its sound is off. You keep hearing the stream; click it or press Enter to expand. (#1362)
- **Right-click someone in a voice room** in the channel list for their menu: profile, volume, Mute for Me and the moderation you may use. It works for rooms you aren't in too. (#1344)
- **Messages and typing:** a picture viewer that steps through a message's pictures (name, "2 of 5", Download, Previous and Next, Left and Right keys); a row of eight quick reactions in the right-click menu; picture thumbnails in the composer's file tray; Remove on any file being sent, which stops an upload; a confirmation before deleting your own message that has thread replies; Edit that stays open and keeps your text if the server refuses; a closed thread box when you may not reply. (#1361)
- **Inbox and notifications:** the Inbox counts everything unread (DMs, mentions and replies) and so does the tray; Dismiss on every mention row; sounds play when desktop notifications are off (two separate switches now); Do Not Disturb starts at 22:00 to 08:00 instead of silently meaning all day; a mention keeps its own pop-up; an @here or @channel mention says "mentioned everyone". (#1370, #1367)
- **Leave a community, with a message length counter** in the composer. (#1230)
- **A member's full role list on the profile.** (#1249)
- **Make a channel private or public later,** from Edit Channel, with what changes for whom. (#1371, #1374)
- **Admin and settings:** reset a user's password with a visible, generated password you can copy; last seen in the user list; instance invites with no community, copied when created; the Banned number on the dashboard opens the banned users; each right in settings works on its own (add people to a private channel, remove them, see timeouts). (#1374, #1372)
- **A blocked 1:1 DM shows a notice with Unblock.** (#1288, #1281)
- **Typing stops showing after 5 seconds without typing,** not only when you send. (#1208)
- **Middle-click paste on Linux,** pasting the text you last selected; selecting text makes it available to other apps. A password field never shares its text. (#1361)
- **Debug logging for 24 hours and log export,** with debug lines for connections, REST, voice and the platform. (#1339, #1342)
- **Role pills in the members list stay within two fifths of the row** beside long names. (#1227)
- **Calls say why they ended or failed.** Joined from another device, removed, channel closed, lost connection (with Retry), no access, channel gone or call declined; a failed join says whether the network blocks voice, the server can't be reached, you lack permission, the channel is gone or the server failed, with Retry only where it helps. If answering a DM call fails, it rings again so you can press Accept again. The mic, camera and share buttons say why they're off ("You can't speak in this channel", "Timed out: you can listen until 3:40 PM"). (#1413)
- **Call view and voice list:** a speaking ring also on cameras you haven't opened, profile pictures on tiles without video, Live and camera buttons in the voice room's list to watch or stop watching, a row in Spotlight when someone else starts sharing (Watch, Dismiss), and deafened and moderator-muted marks in rooms you aren't in. (#1413)
- **Chat:** pictures in the composer's tray as thumbnails, Download in the video player's bar, and a group DM's members grouped Online and Offline with live presence. (#1413)
- **Navigation:** each community reopens on the text channel you last viewed, also after a restart; your account card shows your custom status, Idle or Offline. (#1413)

#### Web and Electron apps

- **Idle people show as away** in members, friends, DMs and profiles; your own idle or active change is sent at once. (#1381, #1379)
- **Leave a community, with a message length counter.** (#1242)
- **A member's roles and "Member since" on the profile.** (#1250)
- **A blocked 1:1 DM shows a notice with Unblock.** (#1287)

#### Android app (alpha)

- **Tablets and unfolded phones** keep the channel or conversation list beside the chat, with the call bar under it; settings show their list beside the open section; and a phone on its side keeps the phone layout. (#1392, #1388, #1380, #1404)
- **Calls:** a participant sheet (volumes, Mute for Me, moderator mute and remove), a call details sheet with a join-failure report, call sounds and connection quality, the soundboard, push to talk, front/back camera flip, Watch and Stop watching for cameras and screen shares, and immersive landscape fullscreen for a screen share. (#1273, #1291, #1282, #1311, #1327, #1332, #1328)
- **The phone's own call system for DM calls** (Settings > Voice & video > "Use the phone's call system"): answer from a headset, car or watch, start and hold DM calls, and have a cellular call put yours on hold. Off by default while it is tried out. (#1383, #1391, #1393, #1397, #1398, #1400, #1403, #1409, #1394)
- **Sign in:** create an account and reset a password in the app, sign in with the browser in a Custom Tab (back through an app link), and autofill for sign-in and new passwords. (#1202, #1320, #1317, #1213)
- **Chat:** member list with online and offline, profile sheet from a member, author or mention, pinned messages, search in a channel or DM, an unread divider that opens at the first unread plus a new-messages bar, "Seen by" under your newest DM message, custom emoji in message text with recently used ones, a GIF tab, in-app image and video viewer, inline audio playback, share into the app from other apps and take a photo or video, links into the app with Copy message link, a channel sheet with notification level and Mark as read, and the Mentions page with older notifications and dismiss. (#1194, #1228, #1254, #1255, #1240, #1318, #1244, #1245, #1234, #1325, #1256, #1252, #1239, #1316)
- **Notifications:** sounds follow the ringer mode, Reply and Mark as read buttons, and conversation notifications. (#1210)
- **Friends and communities:** friends, requests, add by username, block and unblock; create and join a community, with invite links opening the join sheet; community Overview and Delete community with a typed confirm; a blocked 1:1 DM shows a notice with Unblock. (#1257, #1233, #1269, #1289)
- **Community settings, as on the desktop:** Channels, Private channels, Webhooks, Roles (give and take roles, and a channel's Permissions with the same presets), Members, Mention groups, Custom emoji and Soundboard. (#1276, #1283, #1290, #1301, #1308, #1295, #1304)
- **Moderation:** from a profile or the members sheet, and Settings > Moderation with bans, timeouts and the moderation log. (#1277, #1293)
- **Instance admin:** dashboard, users, invites, settings, communities, roles and storage. (#1331, #1333)
- **Also:** TalkBack announces messages arriving while you are scrolled up, plus a polish sweep (About and licences, retry actions, predictive back). Log files, 24-hour debug logging and log export. (#1324, #1326, #1341, #1343)
- **Shows idle people as away** and tells others you're idle while the app is in the background but still connected. (#1387)

#### Server (all apps)

- **The server works out idle (away) status.** After five minutes with every device idle, a user's presence becomes `idle`: the presence endpoints gain `status` and `idleUserIds`, and `userOnline` is sent again with `status` when someone goes idle or comes back. One active device keeps you online. (#1379)
- **Reading a chat on one device clears its notification on your other devices,** including an Android phone with the app closed. Messages that arrived after the one you read stay. (#1367)
- **The server records when each user was last active,** shown to admins only. (#1372)
- **Block state for 1:1 DMs** is sent to the apps (`USER_BLOCKS_CHANGED`). (#1281)
- **`dmVoiceCallStarted` says when the call started.** (#1394)
- **Leaving a community cleans up like a kick, and the owner can't leave.** (#1214)

### Changed

- **A window shorter than 480 uses the phone layout in every app,** whatever its width, as Discord does. (#1380)
- **The `general` channel can't be deleted** (it can still be renamed); the server refuses it and the desktop app no longer offers it. (#1371, #1374)
- **An @here or @channel mention says "mentioned everyone"** in the web and native apps. (#1367, #1370)
- **The Android app's notification sound choice is gone,** replaced by a link to Android's notification settings. Android decides the sound, so the choice did nothing on the phone. (#1370)
- **The native apps' @ and # suggestions put the best match first:** an exact name, then names that start with what you typed, people ahead of groups and `@here`. (#1361)
- **The native apps use the server's upload limit** in both composers, instead of a fixed 10 MB (see Fixed). (#1198)
- **The Android app lets you remove an upload while it is waiting or in progress.** A message left with no text, files or replies is deleted, as in the web app. (#1361)
- **Invites in the native apps follow the server's community rules.** (#1263)
- **A server refusal of a settings change shows only the server's words,** without a code prefix, in the native apps. (#1305)
- **An instance owner can moderate past rank,** and Remove timeout follows who set it, in the native apps. (#1278)
- **The Android app is tested and documented against a gap list** that shows what is left. (#1195, #1329)

### Removed

- **The replay worker and every transcoding path:** the worker process, its clip queue, heartbeat, encoder benchmark and metrics, the GPU encoder tiers, its image and Helm and Compose pieces. Clips and downloads are stream copies of the recorder's H.264 chunks. (#1140)
- **Composite replay through LiveKit Egress,** its HLS preview and the `egress_ended` handling, and the recorder's VP8 path (`RECORDER_H264` is gone). The native apps' preview is always the MP4 snapshot. (#1140)

### Fixed

- **The native desktop app uploads files over 10 MB.** Released native desktop builds (0.13.4 and earlier) refuse any file over 10 MB, whatever the server allows (up to 1 GB), and the server never saw the upload. The native desktop and Android composers now use the server's limit, and the error names it ("exceeds the 5 MB size limit"). If you can't update yet, upload large files from the web app. (#1198, issue #1412)
- **Screen shares from the native desktop apps ramp to their bitrate, so they and their replays stop macroblocking.** The sending connection had no maximum, so a 3440x1440 share at 60 fps sent its top layer at about 1.6 Mbps against the 17.3 Mbps it is allowed; it now has a 100 Mbps ceiling and the top layer reaches its rate within seconds. Replays of busy desktop shares get bigger (up to about 2 MB a second); static screens stay small. (#1201, #1156)
- **The native apps' mic works again after a moderator's mute or a timeout ends,** and you can join a voice channel to listen without the right to speak. The mic button says "You can't speak here right now" when you can't. On Android the mic no longer opens by itself when a mute is lifted. (#1347, #1363)
- **The native apps now really count as idle,** and idle lasts through heartbeats and reconnects. (#1390)
- **Pins and reactions keep what you chose** on a slow connection. (#1402)
- **A DM call you already declined or answered no longer rings a second time** in the native apps. (#1395)
- **Making a channel private no longer locks you out of it,** `@here` notifies the people who are online (it notified nobody), and signing up with an invite says so when it fails. (#1371)
- **Marking a chat read survives your own concurrent mark-read** instead of failing. (#1323)
- **The notification count leaves out dismissed notifications,** a new notification survives an older list answer, and an unread open right after sign-in waits for the counts. (#1370, #1248, #1247)
- **A timeout, role or permission change that lands while a community's permissions load now shows in the native apps,** and the Android channel list no longer flashes empty when a community first loads. (#1217)
- **A pending reply quotes its parent at once** in the native apps. (#1169)
- **The native desktop app:** captures replay clips on older servers and keeps a looping preview going (#1351); `#channel` mentions work, custom emoji are sent as emoji, a private channel's member list shows only people who can read it, and a channel that can't load says so with Try again (#1348); webhook posts show the webhook's name instead of "[Deleted User]", "0 online" no longer shows while members load, and a failed edit keeps what you typed (#1361); it says when the computer's password store can't keep you signed in, and Change server no longer signs you out early (#1375); a failed save of notification settings says so (#1370); the Sidebar strip tiles fit narrow windows (#1345); the Edit Channel buttons stay in view in a short window (#1374).
- **Android:** `#channel` mentions show by name and open, custom emoji copy as `:name:`, and a private channel lists only its own members (#1353); avatars and community pictures show (#1197); joining a call right after leaving one keeps it running (#1399); a call tapped while sign-in completes is held, not dropped (#1313); a pins list whose fetch lands during its first read no longer stays loading (#1314); the remote-content gate never opens before its setting says on (#1334); typing stops after 5 seconds idle (#1206); settings stores prune on every stack change (#1310); and fewer native crashes: LiveKit's ICE candidate used after dispose (#1264), a room closing mid-publish (#1297), and the mic prewarm that could hand WebRTC an empty buffer (#1294), and a closed session's LiveKit room is released (#1271).
- **Your mic no longer goes silent right after you join a DM call, in the web and Electron apps.** If the mic was slow to open, you showed as unmuted but nobody heard you. (#1419)
- **The noise gate stays on after you stop sharing your screen, in the web and Electron apps.** Before, your background noise was sent until you muted or changed device. (#1419)
- **Deleting a voice channel ends its call.** Before, people could keep talking in a channel that no longer existed. (#1416)
- **A message that fails to send while you are scrolled back is no longer lost in the web app.** It says so and puts your text and files back. (#1416)
- **Removing a community picture or banner also deletes the old file from storage.** (#1416)
- **Unpinning a message right after pinning it no longer gets undone, in the native apps.** (#1411, #1422)
- **Native desktop: replay keeps working when you stop sharing and quickly share again.** The old share's stop could end the new share's replay buffer. (#880, #1422)
- **Switching a channel back to the Normal preset lets members attach files again, in the web and native desktop apps.** Native desktop also lets you pick Normal without having the attach permission yourself. (#1307, #1422)
- **Native desktop: Do Not Disturb hours are saved together**, so changing one time can no longer turn it into all day. (#1422)
- **Native desktop: screen readers announce the name of dialogs, sheets and drawers.** (#1360, #1422)
- **Native desktop: the call returns to your mic and speakers when they are plugged in again** (or stays on the default if they won't open), and the video player's controls stay readable over a tall video. (#1413)
- **Android: your mic no longer stays silent now and then when you join a call.** The app could switch it on before the call was ready; it showed as on, but nobody heard you. (#1424, #1425)
- **Android: muting yourself while a call reconnects now sticks.** Your mic could come back on while the app showed it as muted. (#1425)
- **Android: saving a notification setting no longer turns an all-day Do Not Disturb into 22:00 to 08:00.** The screen now says when no hours are set, and the hours are changed only when you change them. (#1417)
- **Android: an instance admin page no longer stays on "loading"** when two updates arrive at almost the same time. (#1417)
- **Android: the instance role editor and the instance settings ask before unsaved changes are left.** Leaving them by Back or a tap in the settings list now shows the "Careful" bar instead of dropping what you typed. (#1404)
- **The Android app no longer flashes an empty chat when a channel opens at its first unread message,** and no longer places the list from the previous visit's messages when you open the channel again: a command's result now waits for the messages it loaded. (#1319)

### Dependencies, tests, CI and tooling

- Dependency bumps: the development minor and patch group (36 updates) and `vite`. (#1336, #1338)
- Tests and CI only, no change for users: the end-to-end and device suites (#1216, #1302, #1350, #1410, #1229, #1275, #1321, #1330, #1300), the Ladle and UI review tools (#1207, #1219, #1365), run-e2e and native build scripts (#1221, #1368, #1369, #1389), the native FFI test count and contract pin (#1231, #1376).

## [0.13.4] - 2026-12-08

### Fixed

- **A native screen share too big for its H.264 encoder is scaled to fit instead of falling back to VP8, and when the encoder fails anyway the app says replay can't record the share.** A 5120x1440 share asked NVENC (4096x4096 at most) for a frame it refuses, so the share switched to VP8 and replay was lost. An H.264 screen share's top layer is now scaled down, aspect ratio kept and both sides even, to the encoder's own maximum (NVENC's and VA-API's caps from their probes; 4096x2304 for Media Foundation, OpenH264 and VideoToolbox) and to H.264 level 5.2 at the chosen frame rate: 5120x1440 at 60 fps becomes 4096x1152, while 3440x1440@60 and 4K60 are untouched, and the voice log says `screen share: H.264 top layer capped from 5120x1440 to 4096x1152 (encoder max 4096 wide)`. When an encoder still fails, Capture Replay shows "Replay can't record this share: your video encoder couldn't handle 5120x1440 at 60 fps. Lower the screen share resolution or frame rate in Settings → Voice & video, then share again." with Capture disabled, and a toast says it once during the share.
- **Native screen shares whose frame rate needs a higher H.264 level than the call negotiated now encode instead of falling back to VP8, so replay stays available.** NVENC refused 3440x1440 at 60 fps under level 5.1 (1,161,000 macroblocks/s against 983,040) with `NV_ENC_ERR_INVALID_PARAM`, and the share switched to VP8. Every H.264 encoder the native app ships (NVENC, VA-API, Media Foundation, OpenH264) now raises the level to the lowest one ITU-T H.264 Table A-1 allows for each layer's size, frame rate and bitrate, and the voice log says so: `encoder H264: level raised from 5.1 to 5.2 for 3440x1440@60`.

## [0.13.3] - 2026-12-08

### Added

- **The Android app updates itself from the signed release feed.** On launch, and at most every six hours, it checks the same Ed25519-signed manifest as the desktop clients, verifies the signature, downloads the APK for the phone's ABI, checks its exact size and SHA-256, and installs it through Android's installer. A non-blocking "Update available (X.Y.Z)" row appears when there is a newer release; Settings → Updates has "Check for updates automatically" (on by default) and "Check now". Android asks once for permission to install apps from this app; after that, updates on Android 12 and later install without a tap. Every APK must be signed with the release key, as before. Obtainium still works as an alternative, but does not need to be used.
- **The Windows desktop app shares its screen through the GPU's H.264 encoder, or Windows' own, so it no longer downloads Cisco's OpenH264.** Media Foundation's H.264 encoder is used: NVIDIA NVENC, AMD AMF or Intel Quick Sync when the GPU has one, and Microsoft's software encoder otherwise. A hardware encoder keeps high-resolution shares smooth instead of dropping frames, and the share is still H.264 (Constrained Baseline, keyframes only when requested) so replay can copy it without re-encoding. Cisco's library is now only fetched on Windows N editions without the Media Feature Pack, where Windows has no H.264 encoder at all.

### Changed

- **The native desktop app lets you choose which H.264 encoder sends your screen share.** Settings → Voice & video → Video encoder lists Automatic (the default) and every encoder found on this computer, with its GPU where known, such as "NVIDIA GeForce RTX 4090 (NVENC)", "Intel UHD Graphics 770 (Quick Sync)" or "Software H.264 (Windows)". A share tries the chosen encoder first and falls back to Automatic if it is gone or fails. Listing encoders activates none. On Linux, NVENC now comes before VA-API in the automatic order, so a desktop with an Intel or AMD iGPU next to an NVIDIA card no longer encodes on the iGPU. The setting stays on this device and is hidden on macOS, which has VideoToolbox only.
- **The native desktop and Android apps ask for a server address as a scheme and a host.** The `https://` / `http://` dropdown sits beside the host field, a pasted full URL fills both, and the app says inline what is wrong with an address before it connects. Choosing `http://` shows that messages and passwords can be read on the network; the saved address is the canonical origin.

### Fixed

- **Replay capture enables as soon as the recorder writes its first chunk, and a trimmed download downloads the trim.** With the passthrough recorder the first chunk lands after the backend's one-shot readiness check, so the capture button could stay at "Getting your replay ready" and the trim preview never refreshed; the recorder now tells the client when a chunk arrives, the check retries quietly until segments exist, and the native app and web client poll the buffer while it warms up. A direct download (`replay/stream`) now accepts the same custom `startSeconds`/`endSeconds` range as a capture, in the backend, web client and native app.

## [0.13.2] - 2026-12-07

### Added

- **On Linux, the native desktop app encodes screen shares with an NVIDIA GPU's hardware encoder (NVENC)** where the driver has one, so those computers no longer need to download Cisco's OpenH264 and high-resolution shares stay smooth instead of dropping frames in software. Nothing touches the GPU until a share starts, and the CUDA context is released when the last share encoder is; machines without NVIDIA use VA-API or OpenH264 exactly as before.

### Fixed

- **On Linux, the native desktop app decodes H.264 on an NVIDIA GPU (NVDEC) and falls back to software decoding if the GPU fails**, instead of showing a black screen; the GPU is released when the last decoder goes.

## [0.13.1] - 2026-12-07

### Fixed

- **Replay clips of H.264 shares failed with `ENOENT … .ffconcat` on deployments with more than one backend replica** sharing the replay volume over NFS. The clip job could run on a replica whose NFS client still cached the clip work folder as missing; the job now creates the folder itself before writing. (#1145)

## [0.13.0] - 2026-12-07

### ⚠️ Breaking changes / upgrade checklist

- **LiveKit: set `video.codec_regression_threshold: 1` for replay.** Screen shares are now H.264 with a VP8 backup. With LiveKit's default threshold (5), one viewer that can't decode H.264 in a call of fewer than five people moves the share to VP8 for everyone, the replay recorder included, and that share's replay stops. Add it to the LiveKit server config (the Compose files, the README examples and the installation docs have it).
- **One additive database migration.** `20261206120000_replay_h264_copy` adds `EgressSession.videoCodec` (nullable) and `ReplayChunk.codec` (default `vp8`), `audioCodec` (default `opus`) and `spsHash` (nullable). No existing row changes: `codec` reads `vp8`, `audioCodec` `opus`, and the other two columns are empty. (#1135)

### Security

- **The native clients update `serde_json` to 1.0.157**, which clears RUSTSEC-2026-0649. (#1143)

### Added

- **Screen shares are published in H.264 with a VP8 backup** in the web, Electron, Android and native desktop apps, so a replay clip of a share is copied without an encode. VP8 is the backup codec: a viewer on an older client that can't decode H.264 gets a VP8 copy of the share, encoded only while someone is watching it. Browsers use their hardware encoder or OpenH264 (Firefox through its OpenH264 plugin); a browser that can't encode H.264 shares in VP8 as before. The native app does the same when it can't encode H.264 on that call: no hardware encoder and Cisco's OpenH264 turned off, still downloading or unavailable, or the library loaded after the call connected (the next call uses it); on x86 Linux it uses the GPU's VA-API encoder when there is one, probed only when a share starts so an NVIDIA driver is not woken. The vendored LiveKit SDK can now carry the second codec and start it only for viewers that need it. Shares keep their resolution and lower the frame rate under load, at every frame rate; cameras are unchanged. The replay capture dialog says when a share stays VP8 and follows the share's codec (MP4 for H.264, WebM for VP8); the web dialog retries once when the server answers "Replay is busy" (503 with `Retry-After`, now readable cross-origin), cancels the retry if the dialog closes, explains a share replay can't use ("Replay needs an H.264 screen share. Update the app, or use a browser that can send H.264."), and names a download after its type. A recording whose video codec changes mid-share ends with a `failed` event (`code=codec_changed`). Self-hosters: see the LiveKit `video.codec_regression_threshold` item in the checklist. (#1132, #1134, #1136, #1138, #1139)

- **Settings → Voice & video → Screen Share: "Use Cisco's H.264 encoder (OpenH264)", on by default.** The native desktop app downloads Cisco's OpenH264 2.7.0 in the background at start, without a prompt, into its own data folder. The download is size-capped, and both the archive and the unpacked library are checked against pinned SHA-256 hashes before anything is loaded; the loaded file is held open for the life of the process. The status line under the switch shows checking, the download percentage, ready with the version, not needed with the OS encoder's name, unavailable, or the failure reason. macOS never downloads, because VideoToolbox encodes H.264 there. Turning the switch off cancels a download; a library already loaded stays until restart, and the line says so. A download that fails on its own is retried twice, then at the next start or when the switch is turned off and on. About shows "OpenH264 Video Codec provided by Cisco Systems, Inc." while the setting is on. (#1132, #1137)

- **Passthrough replay: H.264 shares are clipped without an encode.** The backend now reads the recorder's H.264 chunks. A clip of an H.264 share is the chunks stream-copied into an MP4 (H.264 as published plus AAC-LC, `faststart`), starting at the asked-for time (within a frame or two) rather than at the keyframe before it: the packets from that keyframe on are kept and hidden by an edit list. It runs in the API in a new `replay-clip` BullMQ queue (two at a time per replica), takes seconds even for a 10-minute clip, and needs no replay worker. A download (`replay/stream`) is copied in the request, two at a time per replica; when none frees up within a minute it answers 503 "Replay is busy, try again in a moment" with `Retry-After`. The trim preview of an H.264 share is an MP4 (`GET replay/preview/snapshot/:id` now answers `video/mp4` or `video/webm`). VP8 shares work as before: the replay worker encodes their clips. Every clip is one MP4, also across a change of resolution or encoder settings in the share (`SPLIT_DOWNLOADS_AT_SPS_CHANGE` stays off until that is tried on Apple players). Helm `recorder.h264` and the Compose recorder now default to on. The migration `20261206120000_replay_h264_copy` adds `EgressSession.videoCodec` (nullable: the published track's codec, or, when LiveKit doesn't list it yet at start, the recorder's first chunk's) and `ReplayChunk.codec` (default `vp8`), `audioCodec` (default `opus`) and `spsHash` (nullable); existing rows are unchanged. (#1135)

- **Replay recorder: H.264 shares.** With `RECORDER_H264` (on in the Helm chart and Compose since the backend reads H.264 chunks; the recorder's own default stays false), the recorder records an H.264 share as well as VP8, in the codec it is published in: Matroska chunks (`.mkv`) with the top simulcast layer only, a chunk per decoder configuration, a keyframe at least every 10 s (`RECORDER_KEYFRAME_SECONDS`), and the audio transcoded live to AAC by a small FFmpeg child process, so the chunks can be joined and copied into an MP4 without re-encoding. Chunk events gain `codec`, `audioCodec` and `spsHash`; a share in another codec fails with `code=unsupported_codec`. While it is off, an H.264 share fails as unsupported. The recorder image grows by about 13 MB (compressed) for the FFmpeg binary and its LGPL source. `recorder.enabled` stays off by default. (#1133)

- **Helm chart: `podLabels` for every component.** `backend.podLabels`, `frontend.podLabels`, `recorder.podLabels` and `replayWorker.podLabels` add extra labels to that component's pods, for example for a scheduler or admission webhook that selects pods by label. They are not added to the selector. Defaults are empty, so the rendered chart is unchanged. (#1131)

### Changed

- **Releases come only from a `vX.Y.Z` tag.** The separate `native-vX.Y.Z` path is retired, so the desktop and Android apps ship in the same GitHub release as the server images, the Electron app and the Helm chart. (#1130)

### Fixed

- **The VA-API H.264 encoder no longer corrupts the frame counter from frame 256.** Its slice header wrote the whole picture order count into the 8-bit `pic_order_cnt_lsb` field, so from frame 256 a stray bit landed in `frame_num` and a decoder saw a gap in the reference chain on any share that ran about 8.5 s at 30 fps without a keyframe. It now writes the 8-bit value, and every packed field is masked to its width. (#1143)

### Upgrade notes

- **Set `video.codec_regression_threshold: 1` in the LiveKit config** (the Compose files, the README examples and the installation docs already do). With LiveKit's default (5), one viewer that can't decode H.264 in a call of fewer than five people moves the whole share, the replay recorder included, to VP8 for the rest of the share, and that share's replay stops.
- **The replay migration is additive.** Apply it before starting this release (`prisma migrate deploy`, or the chart's migration Job): it adds `EgressSession.videoCodec` and `ReplayChunk.codec`, `audioCodec` and `spsHash`, all nullable or defaulted, and changes no existing row. Recordings made before the upgrade keep working and read as `vp8`/`opus`. (#1135)

## [0.12.0] - 2026-12-06

This release brings the native clients into the main release: from now on a `vX.Y.Z` tag ships the native desktop app and the Android app together with the Electron app. Calls get a round of controls and opt-in streams, the native desktop app gets spellcheck and a floating call card, and the replay worker can encode clips on a GPU. Self-hosters should read the checklist and upgrade notes below.

### ⚠️ Breaking changes / upgrade checklist

- **One database migration for appearance settings.** `20261119014603_add_load_remote_content` adds `loadRemoteContent` (true/false, default true) to `UserAppearanceSettings`. Every existing user keeps today's behaviour (pictures load). No other data changes.
- **A data migration ends friendships between blocked users.** `20261204235653_remove_friendships_between_blocked_users` deletes every friendship and every pending friend request between two users where either has blocked the other, matching what blocking now does (see Changed). These rows are deleted for good, and unblocking does not bring them back. No schema change.
- **One database migration for passthrough replay.** `20261205120000_replay_passthrough_recording` adds `EgressSession.recording` (default `composite`, so existing sessions are unchanged) and a new, empty `ReplayChunk` table. No existing data changes. (#1093)
- **One new table for the spelling dictionary.** `20261205180000_user_dictionary_words` creates `UserDictionaryWord` (empty to start). No existing data changes.

### Added

- **A personal spelling dictionary per user.** `GET /api/dictionary/words`, `PUT` and `DELETE /api/dictionary/words/:word` keep the words a user's spellchecker should accept, so they reach that user's other devices. Each user sees and changes only their own words; nothing is shared. At most 5000 words of up to 64 characters after NFC normalisation, with no whitespace and not made only of dots; both Unicode forms of a word are one entry. The migration `20261205180000_user_dictionary_words` adds the new `UserDictionaryWord` table; no existing data changes. The native desktop client uses it for its spellcheck. (#1110)

- **Spellcheck in the desktop app's composer.** Misspelled words get a wavy red underline in every composer (channel, DM, thread and edit), checked off the UI thread a moment after you stop typing. Right-click one for up to five suggestions, "Add to dictionary" and "Ignore in this message". Code, links, @mentions, #channels and :emoji: shortcodes are never checked. Settings > Language has the "Check spelling" switch (on by default), the languages to check (English (United States) and English (United Kingdom) are bundled; nothing downloads) and your dictionary, which you can edit there. The switch and the languages are kept on the device; your dictionary is your own and syncs to your other devices, or stays on the device with a server older than this release. (#1115)

- **Settings > Privacy: "Load pictures and previews from other sites".** On by default. Turn it off and the app stops loading pictures from other sites on its own: link previews show their title, site and description with a plain link icon, a GIF link stays a link, and webhooks show their initial instead of their avatar. Other sites then never see your IP address because of a message. GIFs you browse in the GIF picker still load. Both the current and the new design honour it. The setting is `loadRemoteContent` on `GET`/`PATCH /appearance-settings`; older app versions ignore it and keep loading pictures.

**Desktop app (native)**

- **Call bar controls and always-visible connection quality.** The call bar now has Mic, Deafen, Camera, Share screen, More and Leave in one row, and More holds Capture replay, Soundboard, Voice and video settings, Open call view and Connection details. Connection-quality bars are always on screen, in the call bar and the call view; hover, focus or press them for the round trip, packet loss, jitter and what you are sending. (#1113)
- **A floating call card while you watch a stream away from the call view.** Leave the call view while watching a screen share or camera and the stream keeps playing in a small card inside the app window. Drag it to any corner, resize it, or use the keyboard; it has Mute stream, Open call view and Stop watching. Without a watched stream you still get only the call bar. (#1112)
- **Screen-share volume on the tile, and hide your own tile.** A speaker on each remote screen tile mutes the share or sets its volume from 0 to 200%, and it is the same per-person volume as in the participant menu. Your own camera and screen preview each have a Hide button, and a hidden tile leaves the grid. (#1108)
- **Timeout and Ban in the voice menu.** The participant menu in a voice channel now has Timeout (60 seconds up to 1 week, with Undo), Remove Timeout and Ban, for people who may moderate that member. (#1109)
- **Call sound cues and Settings > Sounds.** Muting and unmuting, starting and stopping a screen share, and a failed share now play the same sounds as the web. A cancelled share picker plays nothing. (#1114)
- **Screen-share quality presets.** The share dialog offers 480p, 720p, 1080p, 1440p, 4K and Source, as the web does, with 15, 30 and 60 fps and a line that shows the expected upload. A preset bigger than the picked source is disabled. (#1116)
- **Spellcheck in the composer**, with a personal dictionary that follows you across devices (see above). (#1115)
- **Replay buffers in passthrough mode.** The trim previews a snapshot of the buffer, and a clip is made in the background and saved with a notification when it is ready. The composite path is unchanged. (#1104)
- **App icons.** The Windows app now has its own icon, version information and shortcut icon instead of the generic one. Every icon in the repository is rendered from one source in `branding/` by `scripts/brand-assets.sh`, and a new check keeps them in step. (#1121)

**Android**

- **A new launcher icon, notification icon and splash screen** replace the default ones. (#1121)

- **The Android app gained these features** (the app is built on the same core as the desktop app and ships in the release APK):
  - Threads, with a Follow/Unfollow bell, and thread-reply notifications that open their thread. (#1045)
  - Link cards, GIFs and pictures from other sites, with Settings > Privacy. (#1061)
  - Voice & video settings that make sense on a phone, applied at once. (#1058)
  - DM calls, ringing on a call notification, and a push that rings a closed app. (#1013, #1001)
  - Push through UnifiedPush (ntfy or any other distributor), with the connection to the server as the fallback. (#948)
  - A notification setup guide and troubleshooter in Settings > Notifications, with a status card and a test button. (#1076)
  - A signed release APK, `semaphore-chat-native-X.Y.Z-android-arm64.apk`, on each release, so it can be installed directly or followed with Obtainium. (#1074)

**Web**

- **Voice rooms in the new design are per-person rows.** In the new design's sidebar a voice room is a channel row with one row for each person in it (speaking ring, "(you)", Live, muted and deafened marks), as in the desktop app, instead of a card with a stack of avatars. Clicking a room's row joins it and opens its stage. (#1111)

**Server and ops**

- **Hardware encoding for replay clips.** The replay worker has a new image, `ghcr.io/semaphore-chat/semaphore-chat-replay-worker`, built on our own FFmpeg 8.1.4 (GPL, with the corresponding sources inside the image). `REPLAY_ENCODER` picks the encoder: `libx264` (the default, CPU), `h264_nvenc` (NVIDIA), `h264_qsv` or `h264_vaapi` (Intel, and AMD for VAAPI with a derived image). `REPLAY_HW_QUALITY` (1-51, default 25) sets the quality, and with `REPLAY_ENCODER_FALLBACK` on (the default) a clip the hardware encoder fails on is encoded again with libx264. The Helm chart's `replayWorker.image` now points at it. (#1105)
- **Passthrough replay recording (off by default).** With `REPLAY_RECORDING=passthrough` (Helm: `replay.recording`), a dedicated replay recorder (its own Go service and image) joins a screen share as a hidden, subscribe-only participant and writes it as the sharer sent it, with no live transcoding. Only the clips people make are encoded, by the replay worker, with `REPLAY_ENCODER`. The recorder lines audio and video up from the sender's own clock, so they stay in step. The default stays `composite`, and nothing changes unless you turn it on. (#1093, #1095)
- **Helm: replay worker, recorder and `replay.*` values.** `replayWorker.*` runs the clip encoder (with options for GPU device plugins, a runtime class and node placement), `recorder.*` runs the recorder, and `replay.*` (`recording`, `chunkSeconds`, `encoder`, `encoderDevice`, `hwQuality`, `encoderFallback`, `x264.preset`, `x264.crf`) become the backend's `REPLAY_*` settings. An example is in `values-examples/replay-passthrough.yaml`. The chart refuses to render on a combination the backend would refuse. (#1103, #1105)
- **Private-network push services.** `PUSH_PRIVATE_HOSTS` lets the operator name push services (exact host names, optional `:port`, up to 20) that may live on a private network, such as a self-hosted ntfy. Loopback, link-local and cloud-metadata addresses stay refused. This is what the Android app's UnifiedPush needs on a private network. (#937)
- **Releases include the native clients.** A `vX.Y.Z` tag now publishes the Electron app, the native Linux packages, Windows zip and installer, and the signed Android APK in one GitHub release titled "Semaphore Chat X.Y.Z", with a single `SHA256SUMS`. The release is published only when every file is attached, so neither updater sees a half-finished release. The native update manifest is now `native-latest.json` on that release. (#1122)

### Changed

- **Blocking someone also ends your friendship with them**, as Discord does: `POST /users/block/:userId` now deletes any friendship and any pending friend request between the two of you, in either direction, in the same transaction as the block, and both sides' friends lists update live. Blocking someone you had already blocked now also removes a friendship left over from before this release. A friend request sent while the block is being made can no longer slip past it. Unblocking does not bring the friendship back. Every client (web, desktop, Android) gets the same behaviour from the server.
- **Message links show the address they open.** A link in a message now reads as the address it goes to (a trailing slash on a bare domain, a lower-case host, a non-ASCII host as punycode, a non-ASCII path as `%xx`), in the current and the new design. An address with a user name or password is shown as text, not a link. Link labels and mentions draw in their own left-to-right isolate, and file names and notification text drop bidi control characters. (#911)
- **Streams are opt-in in calls, on desktop and Android.** Joining a call loads only mic and soundboard audio. A screen share's video and audio, and cameras, load only while you watch them, and Stop watching unloads them. Before, the native desktop app played an existing screen share's audio as soon as you joined, and Android downloaded every camera and share. The web app already worked this way. On Android there is no Watch button yet: a tile that is on screen counts as watched (tracked in #1125). (#1124, #1123)
- **Lower GPU and RAM use in native calls.** The desktop app no longer builds a hardware video encoder context (VA-API) it never used, so starting a call no longer wakes up an NVIDIA GPU's driver. (#1106)
- **Android: pictures and GIFs from other sites load by default** against a server that is older than the synced Privacy setting, as on the web. An explicit off stays off. (#1107)

### Fixed

- **Password reset links in emails now open the reset page** (they led to the sign-in page), and the reset token no longer appears in web server logs.
- **Non-ASCII file names from a browser upload are stored as written** instead of garbled. (#911)
- **Replay recordings now use the intended bitrate.** They were stuck at the encoder default, about 2.4 Mbps, because the bitrate was sent to LiveKit in the wrong unit (bps instead of kbps). (#868)
- **Replay no longer fails for up to a minute after you stop or switch a screen share.** Stopping a recording whose LiveKit egress had already ended (or was finishing) returned "Could not stop the replay recorder" (400), and the next share's replay then failed to start with the same error until the minute-by-minute cleanup ran. The server now treats LiveKit's "egress with status … cannot be stopped" and "egress does not exist" answers as already stopped. (#876)
- **Security: `cross-spawn` updated to 7.1.1** to clear a HIGH-severity advisory in a dependency. (#1126)

### Upgrade notes

- **Friendships between blocked users are deleted when the migration runs.** There is nothing to configure. If you want to keep those rows, take a database backup first: they cannot be restored from the app.
- **Replay buffers and clips get larger.** At 1080p expect about 945 MB per 12-minute buffer and 790 MB per 10-minute clip; at 1440p about 1.67 GB and 1.39 GB. Check the free space on the egress volume, and the per-user storage quota. (#868)
- **Desktop app: the old "third-party media" switch is replaced by the synced Privacy setting.** The native desktop app's local switch for pictures from other sites (Settings > Desktop app, off by default) is gone. The app now follows Settings > Privacy, "Load pictures and previews from other sites", which is stored on the server, synced with the web, and on by default, so pictures from other sites start loading for desktop users who had left the old switch off. The old local value is not copied to the server: anyone who wants them off turns the Privacy setting off once. Until the app has the server's answer it loads nothing from other sites. Against a server older than this setting (before v0.11.0), the Privacy switch is kept on the device only and starts from the old local value. (#1041)
- **Native clients now have the release's version.** The native desktop app goes from 0.1.1 to 0.12.0 and the Android versionCode from 1001 to 12000. Obtainium users: change the release filter to `^Semaphore Chat`, so the native release is matched by its title. (#1122)
- **Replay worker image.** If you run the replay worker, the chart now pulls `semaphore-chat-replay-worker`. To keep the backend image with CPU-only encoding, set the repository in `replayWorker.image` to empty. For NVIDIA, Intel or AMD encoding, set `REPLAY_ENCODER` and give the worker the device (see the chart README). Nothing changes if you leave the defaults. (#1105)
- **Enabling passthrough replay.** It needs three things, all in the chart: a ReadWriteMany volume for the segments (`replayStorage.enabled`, for example NFS-backed), the recorder (`recorder.enabled`, which needs a LiveKit URL, key and secret), and the replay worker (`replayWorker.enabled`). Then set `replay.recording=passthrough`. The chart fails to render if one of the three is missing. Every hardware encoder needs the replay worker image and a GPU given to its pod (see the chart README). Start from `values-examples/replay-passthrough.yaml`. Without Helm, run `node dist/src/worker.js` from the backend image as the worker, run the recorder image, and set `REPLAY_RECORDING=passthrough`. (#1093, #1095, #1103)
- **The backend pods restart once on `helm upgrade`.** The chart now writes the five `replay.*` keys into the backend ConfigMap even when replay is unused, which changes its checksum. The values equal the built-in defaults, so behaviour does not change. (#1103)

## [0.11.0] - 2026-11-18

This release is a security fix for stored attachments and the first big step of a new design. The new design is hidden: nobody sees it unless they turn on a per-user setting that the app does not offer yet. Self-hosters should upgrade, because of the two attachment fixes under Security.

### ⚠️ Breaking changes / upgrade checklist

- **One database migration for appearance settings.** `20261115022623_appearance_base_color` adds three columns to `UserAppearanceSettings`: `baseColor` (text), `matchSystem` (true/false, default false) and `newDesign` (true/false, default false). It fills each existing row's `baseColor` from its accent, so existing users keep their look. A row with an accent that no client knows is set to `blue`. It changes the `accentColor` default to `purple`. An account that never loaded the app while the table existed is treated as new: its current design shows the new purple default rather than the old `blue` one. No other data changes. Back up your database before upgrading. (#782)
- **A file declared as `application/octet-stream` now downloads** instead of showing in the browser. (#840)
- **A PDF opened from its direct file URL now downloads** instead of opening in the browser's viewer. The web app never opens files that way, so it is not affected. (#840)
- **SVG, HEIC and BMP attachments show as a file card** with a Download button, not as a picture. (#841)
- No new environment variables, and no new required versions.

### Security

- **Stored attachment types** — Attachment types are whatever the uploader declared. They are now cleaned up (lowercase, no parameters; a type that can't be read becomes `application/octet-stream`) when a file is stored and when it is served, so existing files are covered without a migration. The list of types that always download instead of showing in the browser is wider: the XML family, script types and unreadable types. Responses for stored files (file, thumbnail and replay download) now carry `X-Content-Type-Options: nosniff` and a sandboxing `Content-Security-Policy`. (#840)
- **Attachments drawn as pictures** — Attachments are drawn as pictures and opened in the picture viewer only when they are raster pictures. SVG, HEIC and BMP attachments now show as a file card with Download, in both the current and the new design. (#841)

Upgrade soon. The behaviour changes are listed in the checklist above.

### Added

- **A new design, hidden for now ("Lounge").** Most of this release is the groundwork for a redesign of the app. It only shows for a user whose `newDesign` setting is on, only on a phone-width web window, and the app does not offer that setting yet. Everyone else sees no new design, and desktop, tablet and the desktop app are unchanged. It comes in these parts:
  - **Design kit and tokens.** One set of colours, type, spacing and icons shared by the web and native apps, with a palette made from a single base colour (#775, #776, #778). A web component kit: buttons, form fields, lists, menus, dialogs, avatars, badges, toasts, the Lounge pieces (islands, cards, dock, sheets), layouts, and behaviour pieces such as the toast and overlay hosts (#777, #779, #780, #783, #784, #791, #796, #797, #799, #800, #804). Ready-made chat pieces for the chat screen (#826). Written design guidance and a Playwright check against the kit's stories (#785, #793). The shared rules for how these pieces behave are in a common form for TypeScript and Rust (#787). The settings for this are in the appearance entry below (#786, #782).
  - **The new shell on a phone.** A switch between the current shell and the new one (#798), the Lounge frame and notices (#808), the community dock and "All communities" sheet (#811), the community and members panels (#813), the call bar, voice notice and call surface (#814), sign out (#816), and the community home as the first real screen (#821). Shared data and chat logic now sit under both shells, with no change for current users (#806, #823, #825, #794). Chat screens were built first on a hidden test page (#830, #834).
  - **Chat in the new shell.** The real channel route opens the new chat on a phone for users with the setting on (#836). It has a composer with replies, mentions, attachments and drafts, a message actions sheet, edit in place, and retry or delete for failed sends (#834). Rich rows show link cards, GIFs, a full-screen picture viewer, video and audio that play in place, who reacted, and the reason a send failed (#841). A full-screen thread view and a pinned messages sheet (#844). Voice channels stay in the current design.
  - **Avatar colours.** A person's avatar colour now comes from their user id, so it is the same everywhere (#835).
- Appearance settings gained a `baseColor` (any lowercase `#rrggbb` colour), `matchSystem` (follow the operating system's light/dark setting) and `newDesign` ("try the new design"). `PATCH /appearance-settings` keeps `accentColor` equal to the accent nearest `baseColor`, so clients that only know the named accents keep working; changing `accentColor` to a different accent sets `baseColor` to that accent's primary. Older app versions keep working and do not reset a custom colour: they repeat the accent they already had when the user only changes the mode or intensity, and the server leaves `baseColor` untouched unless the accent actually changes. `GET /appearance-settings` returns all three fields. The web client stores them and the look does not change (#782, #786).
- **Where an unread count belongs.** `GET /read-receipts/unread-counts` entries now say which community a channel belongs to (`communityId`, null for direct messages). Older apps ignore it. (#801)
- **Who is online in one community.** `GET /presence/community/:communityId` returns the online user ids and counts for one community. It needs the same permission as listing the members. (#809)
- The native app reads the new appearance settings, and keeps working with older servers (#790).

### Changed

- Attachments that are not raster pictures are file cards that download (see Security) (#841).
- Tests, CI and tooling only, no change for users: before/after review for native stories (#810), voice and Lounge end-to-end tests (#802, #818), clean-up of test communities (#838), native test fixes (#762, #774), and a `cargo-deny` notice for a dependency that is no longer maintained (#843).

### Fixed

- A chat no longer stays empty when a message arrives while the channel first loads (#836).
- Reading a channel and leaving it within about a second now counts as read; the unread badge no longer comes back (#822).
- A first message that mentions you keeps its mention count instead of showing as plain "new messages" (#822).
- Pressing Enter to confirm an input-method candidate (Chinese, Japanese, Korean typing) no longer sends the half-typed message (#824, #828).
- Removing an attachment that is not the last one no longer takes the next file's preview, and pasted pictures show at once (#827, #834).
- A link with `?thread=<id>` opens that thread once its parent message has loaded; paging a thread of more than 50 replies no longer shows a live reply twice; End and Home keep focus in a long thread (#844).
- Signing out leaves nothing behind for the next account on the same tab: cached data, saved voice connection, drafts and tokens are cleared. A slow or unreachable server can no longer hang sign out, and repeated taps no longer start more than one (#807).
- A call joined from the new design no longer starts the soundboard late or publishes its track twice, so peers don't hear an extra audio element (#819).
- "Match system" now picks the right light or dark mode on the first render (#792).

### Upgrade notes

- Back up your database, then upgrade. The migration (`20261115022623_appearance_base_color`) runs on its own with `prisma migrate deploy`. It adds columns and updates one row per account's appearance settings; no rows are removed.
- If you serve or link to files directly, expect `application/octet-stream` files and PDFs to download rather than open in the browser, and SVG, HEIC and BMP attachments to show as file cards.
- Nothing to do for the new design: it stays off until a later release offers the setting.

## [0.10.0] - 2026-11-13

A security release, from a second audit that also covered the web and desktop apps, deployment files and CI. Several fixes change how an instance is deployed and set up, so read the checklist before upgrading.

### ⚠️ Breaking changes / upgrade checklist

- **One database migration for attachment dimensions.** `20261112090749_file_dimensions` adds two nullable `Int` columns, `File.width` and `File.height`; existing files keep null. Back up your database before upgrading. (#715)
- **Secrets are checked at startup.** The published backend image now runs in production mode and refuses to start with a placeholder, a secret under 32 characters, or the same value for `JWT_SECRET` and `JWT_REFRESH_SECRET`, or a placeholder or short `LIVEKIT_API_SECRET`. Generate each with `openssl rand -base64 64 | tr -d '\n'`.
- **The Swagger UI is off** on that image unless you set `ENABLE_SWAGGER=true`.
- **LiveKit settings are all or none.** In production set `LIVEKIT_URL`, `LIVEKIT_API_KEY` and `LIVEKIT_API_SECRET` together, or none of them: voice and video are optional.
- **`helm upgrade` can now fail at render.** It refuses empty, placeholder, short (under 32 characters) or identical JWT secrets, a placeholder or short LiveKit secret, an empty or default bundled Redis password, and an empty bundled PostgreSQL password. `DATABASE_URL` moves out of the ConfigMap into a Secret that `helm uninstall` leaves behind.
- **First-run setup needs the setup token** from the backend log (`REQUIRE_SETUP_TOKEN`, default on), or one you choose with `SETUP_TOKEN`. An instance that is still waiting for setup gets a new token on upgrade.
- **Behind a reverse proxy, set `TRUSTED_PROXIES` on the frontend container.** It is empty by default, so nginx ignores `X-Forwarded-For`. `docker-compose.prod.yml` now publishes the frontend on `127.0.0.1` only.
- **Auth cookies follow `COOKIE_SECURE`** (default `auto`: Secure when the request came over HTTPS). Behind an HTTPS proxy, `auto` needs `TRUST_PROXY` set.
- **Sign-in and password-reset limits.** Ten failed sign-ins in 15 minutes lock that account for that client, and forgot-password sends fewer emails.
- **Older desktop builds and web tabs that haven't reloaded can't deafen** in a voice call until they update, and joining a call while deafened fails on them.
- **Changing the server URL in the desktop app signs you out.**
- **New limits** on image size, push subscriptions, DM group size and reactions, and **the last holder of a community's top role can't leave or lose it**.
- **Presence is private.** Online and offline status only reaches people you share a community, a DM or an accepted friendship with.

### Security

- **Setup takeover** — On a new instance the public setup status endpoint handed out the setup token, so whoever reached the instance first could finish setup and become its owner. The token now comes from the backend log (or a `SETUP_TOKEN` you set), is never returned by the API, no longer expires after 15 minutes, and a token an older version may have shown is replaced. The setup wizard asks for it.
- **Placeholder and reused secrets** — Anyone who knew a published sample secret could sign access tokens for any user, or join and control every voice room. The backend now refuses to start outside development and test with a missing, placeholder, short or reused JWT or LiveKit secret, naming each variable but never its value. The docs and Helm defaults no longer ship placeholders.
- **Swagger UI** — The API explorer is off by default on the published image.
- **Sign-in and password-reset abuse** — Password sign-in is refused for 15 minutes after 10 failures for one username from one client, counted per client so nobody can lock someone else out, and a successful password reset clears it. Forgot-password sends at most 3 emails an hour per address and client, and 10 an hour per address in total, and answers the same either way. The socket handshake limit now treats an IPv6 client as its whole /64.
- **Client addresses behind a proxy** — Behind a reverse proxy every client looked like the proxy, so one client could use up the rate limits for everyone. The frontend nginx now takes the client address from `X-Forwarded-For` only from proxies you list in `TRUSTED_PROXIES`, rate-limits per client and passes the backend only that address. The auth cookies' `Secure` flag follows the request's scheme, and the backend warns at startup when it can't see it.
- **Helm deployments** — `DATABASE_URL`, with the database password, is no longer in a ConfigMap. The chart can render ingress-only network policies, and refuses default or empty Redis and PostgreSQL passwords. The Compose docs no longer include a container with Docker socket access by default, and set Redis and PostgreSQL passwords.
- **Roles and ranks** — Assigning a role now also checks the allows of that role's channel overwrites, and members can't remove a role that restricts them in a channel. Community moderators and admins never outrank the instance owner, for moderation, removing members and role changes. The last holder of a community's top role can't leave or lose it, and two co-admins can't demote each other out at once.
- **Voice** — A call token could rename its participant and rewrite its own metadata and attributes, including the signed attribute session revocation finds it by. It no longer can: the server sets the deafened state. Changing a role or a channel's permissions now takes live voice access away from people who lost it, instead of at their next join. Kick, ban and timeout now also find people who cleared their voice presence but stayed connected. The refresh of a DM call's presence honours blocks and the real LiveKit room, so a blocked user can't keep ringing the person who blocked them.
- **Moderation events** — Community-wide ban, kick, timeout and lift events no longer say who acted or why. The person affected still gets both, and the moderation log keeps them.
- **Presence** — Online and offline status went to every connected user and could be looked up for anyone. It now reaches only people who share a community, a DM or an accepted friendship, and others read as offline. The instance owner has no exception.
- **Blocks** — Adding a member to a community is refused when either user has blocked the other.
- **Uploads** — Images over 50 megapixels are refused, and every image and video decode is capped, one runs at a time and others wait. One small file could use gigabytes of memory and crash the backend. Audio and video uploads must now match their declared type, so arbitrary bytes can't be stored as a video and handed to FFmpeg. Storage quota is reserved atomically, so uploads sent in parallel can no longer pass the check together.
- **Link previews** — The address check now runs when the connection is made, not in an earlier lookup, so a name that answers differently the second time can't reach internal hosts.
- **Desktop app** — The refresh token is bound to the server that issued it, and changing the backend URL signs you out, so a token is never sent to a different server. The window can only navigate to the app itself, and only the app page may use the desktop bridge, so a file dropped onto the window can't read the token or capture sources. Third-party images, such as GIFs, link previews and webhook avatars, load without a Referer.
- **Limits** — User search treats `%` and `_` literally and caps the user list, welcome invite codes are fully random, request logs no longer carry webhook secrets, push subscriptions are capped at 10 per user, with at most 5 sends at once, DM groups at 20 members, reactions at 64 characters and 50 distinct emoji per message, and page sizes are clamped. Thread replies obey slow mode, and posting a clip to a channel follows the channel's timeout and slow mode.
- **Build and release pipeline** — Third-party GitHub Actions are pinned to commit SHAs, pull-request jobs get read-only tokens, the image vulnerability scan runs before the image is pushed, Dependabot waits a week before proposing new GitHub Actions and Docker releases (security updates skip the wait), and only npm updates are auto-merged. `SECURITY.md` lists the supported versions.
- Dependency updates for published advisories: `fast-uri` (ships in the backend image), and the build and development tools `decode-uri-component`, `follow-redirects`, `joi`, `zod`, `qs`, `vite` 6 and `serialize-javascript`.

### Added

- The web client now refreshes the ban list and the moderation log when a ban is lifted. (#683)
- Clients now learn when a timeout ends on its own, so posting and voice controls come back without a reload. (#684)
- A user added to or removed from a private channel now sees it appear or disappear in every client without a reload. (#681)
- Creating or deleting a custom emoji, soundboard sound, alias group or webhook now refreshes the matching lists in every client without a reload. (#682)
- Declining an incoming direct-message call. In a 1:1 conversation the caller's call ends and says it was declined; in a group conversation only the person who declined stops ringing. (#638)
- An invite link now works for someone who already has an account: a signed-in visitor to the join page adds their account to the invite's communities instead of registering again, and the API reports which communities were joined or skipped. (#589)
- Image and video attachments now report their display `width` and `height` in pixels, so clients can reserve space before the file loads. (#715)
- Image attachments now get a JPEG thumbnail (longest side at most 480 px, EXIF orientation applied, metadata stripped) generated at upload and served from the same `/api/file/:id/thumbnail` route as video thumbnails, with the same access checks and cache headers. The web client shows the thumbnail in message lists and keeps the original for the lightbox. Animated GIF, APNG and WebP thumbnails are their first frame. Images already within 480 px and SVGs get no thumbnail, so clients use the original; generation is best-effort and existing images are not backfilled. Upload responses now report `hasThumbnail`. (#715)
- GIF search and trending results now also report a medium rendition (Giphy's `downsized_medium`, else `downsized`, else the original) with the width, height and byte size of the original, medium and preview renditions, so clients can pick the lighter file and reserve its box before it loads. URLs are only passed through when they are https on a Giphy media host, and unusable sizes are omitted rather than `NaN`. (#745)
- `REQUIRE_SETUP_TOKEN` and `SETUP_TOKEN` for first-run setup, `COOKIE_SECURE`, and, on the frontend container, `TRUSTED_PROXIES`. The Helm chart gets `backend.requireSetupToken`, `frontend.trustedProxies`, `postgresql.external.existingSecret` for an external database's connection string, and optional ingress-only network policies (`networkPolicy.enabled`).
- `POST /dm-groups/:id/voice-presence/deafen`, so a direct-message call can show your deafened state now that clients can't set it themselves. The channel deafen endpoint does the same for channels.

### Changed

- The default Community Admin role (new communities, and "reset defaults") now includes banning members. Existing communities keep their current Community Admin role until someone resets the defaults, and since a reset now grants banning, only someone who already holds ban rights there (or the instance owner) can run it: a Community Admin of an existing community gets a 403 from "reset defaults". (#692)
- Friend requests, acceptances, declines, cancellations and unfriending now reach the other person's clients immediately, so the friends list and pending requests no longer need a reload. (#645)
- A new direct-message group, a new member in one, and someone leaving one now reach every member's clients as it happens, instead of at the group's next message. (#646)
- Marking notifications read (read-all, dismissing one, or reading a channel or direct message) now updates the badge and the list on your other devices. (#647)
- A change to your own instance roles now updates what your client lets you do, such as creating a community or opening the admin page, without a reload. (#654)
- Soundboard sounds now have a 30-second length limit at upload, so a small low-bitrate file can no longer play for minutes. (#677)
- The web client's GIF picker now sends the medium rendition of a picked GIF (falling back to the original when the server offers none), so a picked GIF message no longer downloads a multi-megabyte original. (#745)
- The setup wizard's last step asks for the setup token and says where to find it.
- Community-wide ban, kick, timeout and lift events no longer carry `moderatorId` or `reason`. Clients that showed who acted in a community's live feed should read the moderation log.
- The Compose examples set Redis and PostgreSQL passwords from `.env` and pin their images, and the IP-watcher container is an opt-in extra; a host cron job is the documented default.

- **Dependencies** — Prisma 7.10.1. (#763)

### Fixed

- The web register page now follows the server's registration mode: closed shows a "registration is closed" message with a link back to sign in (and the sign-in page hides its register link), open makes the invite code optional, and invite-only still requires it. (#733)
- The incoming-call banner now stops ringing when you decline or answer on another device, and when the caller hangs up before anyone answers. (#638)
- Banning, kicking and timing out a member now work for the instance owner moderating a community they hold no role in, as unbanning, lifting a timeout and removing a member already did; the owner still can't moderate themselves. (#679)
- Community administrators can create, list and delete invites for the community they run without an instance role; an invite naming another community, or none, still needs instance invite authority. (#685)
- A moderator who can set timeouts but not see the ban list can now see the timeout list. (#688)
- Saving a role now checks only the permissions the edit adds, so a role that holds a permission you lack can still be renamed or have permissions removed. (#690)
- A moderator can now remove someone from a voice call without kicking them from the community, and the voice presence response tells clients which participants the caller may moderate. (#663)
- Lifting a server mute no longer fails against a stock LiveKit server: it gives the participant their microphone permission back and lets them unmute themselves. (#676)
- The API now explains that the per-channel role lookup returns community roles without the channel's permission overwrites, and points clients at the channel capabilities endpoint for per-channel decisions. (#644)
- Channel permissions now report whether you can pin messages, delete anyone's messages, and keep seeing removed ones, so a client doesn't have to work it out from your roles. (#639)
- The `deleteMessage` event says whether the message was removed by a moderator (kept for moderators) or deleted for good. (#640)
- Refusing a message in a blocked 1:1 direct message now carries the error code `DM_BLOCKED`. (#641)
- Message search takes a `continuationToken` and answers with an `X-Continuation-Token` response header, so results can be read page by page. (#643)
- Notification list entries carry the channel name, and the live notification event carries the thread's parent message id, so both say the same thing. (#649)
- Notification settings accept an empty string to clear a do-not-disturb time, as well as an explicit `null`. (#651)
- `GET /notifications` takes `includeDismissed` (default true); pass `false` to leave dismissed notifications out of the list and the total. (#648)
- `GET /notifications?unreadOnly=false` now returns read notifications too, instead of treating `false` as `true`. (#657)
- `GET /notifications` now reports the total number of matching notifications instead of the size of the page. (#658)
- Server muting a participant answers HTTP 200, as the published API says, instead of 201. (#666)
- A block now also stops reactions in a 1:1 direct message; removing your own reaction still works. (#642)
- Capturing a replay accepts a custom range starting at 0 and rejects an invalid duration even when a range is sent. (#669)
- The member list in the web client now refreshes after a ban, kick or timeout. (#680)
- A replay capture refused because you cannot post in the target channel or conversation no longer leaves a clip in your library or uses your storage quota. (#667)
- A replay capture range that starts after the buffered part of the recording is refused with a clear message instead of reaching FFmpeg with a negative duration, and an end past the buffer is clamped to the buffer end. (#668)
- The voice presence endpoints now return the same user shape as the socket events, without the internal LiveKit session id. (#671)
- A kicked or banned user no longer receives the kick or ban event twice. (#673)
- Two people joining a DM call at the same moment announce the call as started only once. (#662)
- Reordering community roles keeps every role above the Member role, even with ten or more custom roles. (#691)
- The web role editor can grant and revoke the replay capture permission. (#693)
- Adding a member to a private channel now returns the added user with the membership. (#697)
- Creating or renaming a role no longer accepts a blank name: surrounding spaces are trimmed and the name must keep at least one character. (#702)
- Moderation log entries now say which message they are about, so a deleted or pinned message can be linked from the log. (#703)
- Creating a webhook returns a full URL even when `PUBLIC_APP_URL` is not configured, built from the address you reached the server on. (#696)
- Revoking all other sessions answers 400 with a specific error code when the current session can't be identified, instead of a 401 that clients took for an expired login. (#655)
- A replay buffer you stopped normally no longer announces `replayBufferStopped` a second time on the next session-info poll. (#670)
- Refreshing DM call presence refuses a non-member with 403 and reports a failed refresh instead of pretending it succeeded. (#672)
- The soundboard track is accepted when a member's publishing is restricted but they may speak; a server-muted or timed-out member still can't publish it. (#659)
- Native clients can report a failed voice join with the platform value `native`. (#661)
- The moderation log action filter rejects unknown values with a 400 and lists the allowed values in the API contract. (#687)
- Force-deleting a community from the admin page now tells its members it is gone, instead of leaving it in their list until they reload. (#707)
- First-run setup now saves the instance name and description you enter, so they appear in instance settings. (#708)
- Two first-run setups submitted at the same time now create a single owner, and the second is refused. (#709)
- The setup wizard uses the same username and password rules as registration, so it no longer accepts a password the server rejects. (#710)
- Deleting an instance role now requires the same authority as creating or editing it. (#711)
- Instance settings now enforce the same storage quota and maximum file size limits as the storage settings. (#712)
- GIF search and featured reject a limit outside 1 to 50 with a 400 instead of passing it to the provider. (#713)
- The API contract no longer lists the VAPID private key as part of the instance settings response. (#714)
- `GET /notifications/channels/:id/override` now answers JSON `null` when there is no override, instead of an empty 200 body that generated clients could not decode. (#650)
- The public invite lookup now answers 404 with a reason (unknown, expired, used up or disabled) instead of an empty 200 body, and the join page says why a link cannot be used. (#653)
- A replay clip download is limited to one at a time per user (a second request answers 429), and its temporary file is always removed, including when the client disconnects or FFmpeg fails. (#674)
- Replay clips now report their `width` and `height`, like uploaded videos, so clients can reserve the clip's box before it loads. (#728)
- Registration now follows the instance's registration mode: sign-up is refused when registration is closed, needs an invite code when it is invite-only, and needs no code when it is open (a code sent anyway is still validated and redeemed). (#652)
- The concurrent-setup protection above answered 500 on a fresh instance, because its database lock returned a value the database driver could not read. Setup now completes.

### Upgrade notes

- **Secrets.** If the backend exits at startup with a message naming `JWT_SECRET`, `JWT_REFRESH_SECRET` or `LIVEKIT_API_SECRET`, replace each named value with `openssl rand -base64 64 | tr -d '\n'` (the two JWT secrets must differ). Changing the JWT secrets signs everyone out. For LiveKit, set the new secret on your LiveKit server's keys as well. Instances that never set `NODE_ENV` are held to the same rules, because the published image now sets `NODE_ENV=production`.
- **Voice is optional.** Set all three of `LIVEKIT_URL`, `LIVEKIT_API_KEY` and `LIVEKIT_API_SECRET`, or none. A partial set stops the backend from starting.
- **Swagger.** To keep the API explorer on a production image, set `ENABLE_SWAGGER=true`.
- **Helm.** Set `secrets.jwtSecret` and `secrets.jwtRefreshSecret` (or `secrets.existingSecret`), `redis.auth.password`, `postgresql.auth.password` and the LiveKit values, or `helm upgrade` fails at render before changing anything. The chart does not generate secrets. `DATABASE_URL` now lives in the `<release>-database` Secret, which is created as a hook and which Helm leaves behind on `helm uninstall`: delete it yourself then. With an external database, `postgresql.external.existingSecret` keeps the connection string out of your values. If you turn on `networkPolicy.enabled`, also set `postgresql.primary.networkPolicy.allowExternal=false` and `redis.networkPolicy.allowExternal=false`, or the bundled databases still accept every pod.
- **Compose with older examples.** `POSTGRES_PASSWORD` only takes effect when the database volume is first created. If your database still uses `semaphore` as its password, keep it in `.env` or change it in the database first. See the note in the Docker Compose guide.
- **First-run setup.** Read the setup token from the backend log (`docker compose logs backend | grep "Setup token:"`, or `kubectl logs -l app.kubernetes.io/component=backend --tail=-1 | grep "Setup token:"`) and paste it into the wizard. For unattended installs set `SETUP_TOKEN` (16 characters or more). An instance that was waiting for setup when you upgraded has a new token, so earlier ones stop working. `REQUIRE_SETUP_TOKEN=false` restores the old flow, for instances nobody else can reach.
- **Reverse proxies.** If a proxy sits in front of the frontend container, set `TRUSTED_PROXIES` there to the proxy's addresses (the docs list the private and loopback ranges), and only when clients can't reach the frontend port directly: set while the port is open, clients can fake their address. Left empty behind a proxy, every client shares the proxy's rate limits. `docker-compose.prod.yml` now publishes the frontend on `127.0.0.1` and sets the private ranges, so a proxy on another host needs a change there. The Helm chart sets them only when the ingress is on and the frontend Service is `ClusterIP`. Have the proxy send `X-Forwarded-Proto`, and keep `TRUST_PROXY` equal to the real number of hops: the backend warns at startup when `COOKIE_SECURE=auto` has no `TRUST_PROXY`, and its cookies then lose `Secure`. If all access is HTTPS, set `COOKIE_SECURE=true`.
- **Desktop and web clients.** Update the desktop app and reload open web tabs. Until then deafening in a call does not work, and joining a call while deafened fails. Changing the server URL in the desktop app now signs you out, and a desktop session saved by an older build is accepted once and bound to its server at the next refresh.
- **New limits that clients may hit.** Images over 50 megapixels are refused at upload with a 422, and audio or video uploads whose content doesn't match their declared type are refused. Beyond the limits listed under Security, an 11th push subscription, a group of more than 20, a reaction over 64 characters or a 51st distinct emoji on a message is refused with a 400, and an upload that doesn't fit your storage quota gets a 413.

## [0.9.0] - 2026-11-11

One wire contract for REST and sockets, sends that are safe to retry, and clear reasons when a send is refused. It also closes a gap that let the instance owner read direct messages they weren't part of.

### ⚠️ Breaking changes / upgrade checklist

Check these before upgrading. Each one is covered under **Upgrade notes** below. There are no new environment variables.

- **Two database migrations for message nonces.** `20261105200000_message_client_nonce` adds the nullable `Message.clientNonce` column and the `MessageNonceTombstone` table. `20261105200100_message_client_nonce_index` then builds a unique index on `(authorId, clientNonce)` with `CREATE INDEX CONCURRENTLY`, so sending and reading stay available while it runs. Existing messages have no nonce, so the index can't conflict with them. (#627)
- **Direct messages are members-only, instance owners included.** An instance owner who isn't in a DM can no longer read it, post in it, react in it or add themselves to it. (#627, #628)
- **REST sends behave like socket sends.** `POST /messages` now applies timeouts and slow mode and broadcasts the message. Bots and integrations that post over REST can be refused during a timeout or slow mode. (#627)
- **Leaner message payloads.** Messages no longer carry `searchText`, `webhookId`, or span `id`, `messageId` and `position`. Socket events no longer carry the voice user's internal `sid`, and DM and notification lists no longer carry raw database rows. No released Semaphore app reads any of these, so older desktop apps keep working. Third-party clients should check. (#627)

### Security

- **Direct messages** — The instance owner skipped every permission check, which also covered direct messages: an owner could read any DM's messages, search, threads and attachments, post in it, or add themselves to the group. A DM now needs membership whatever the instance role. Community and channel access for owners is unchanged. (#627, #628)
- **Dependency advisories** — Updated `nodemailer` to 10.1.4. (#617)

### Added

- `POST /messages/dm`, the REST equivalent of sending a direct message. (#627)
- **Safe retries.** A send can carry a `clientNonce`. A retry after a lost acknowledgement returns the same message instead of posting it twice, and a deleted message stays deleted. The web and desktop app use this for channel messages, DMs and thread replies. (#627)
- **Stable error codes.** Every REST error body and socket error carries `errorCode` and `retryable`, next to the existing fields. Socket clients that connect with `auth.protocol: 2` get a typed send acknowledgement; others keep the plain message id. (#627)
- **A strict OpenAPI spec that also describes every socket event** (`backend/socket-events.json`), checked in CI, so clients can be generated from it. See `docs-site/docs/architecture/wire-contract.md`. (#627)

### Changed

- One message shape on REST and the socket, with ISO timestamps and `null` for missing fields. Thread replies gain `replyTo` and `webhook` like other messages. Reaction endpoints return only the reactions. (#627)
- A refused send says why: the failed message shows the server's reason ("Slowmode is enabled…", "Timed out until 6:42 PM"), and a refused thread reply shows it in a notification. Your draft is kept. (#627)
- Socket errors report their real message instead of "Internal server error". (#627)
- The source of the native Rust desktop client now lives under `native/`. It is a work in progress and isn't part of this release; the desktop app you download is still the Electron one. (#626)

### Fixed

- Thread replies and read receipts sent over REST weren't announced to your other sessions or the people in the conversation. (#627)
- Deleting a thread reply left the reply count and "last reply" time too high. (#627)
- The thread reply REST body wasn't validated. (#627)
- On instances served over plain HTTP, sending could get stuck. (#627)
- Pinned videos and images now show their thumbnails in the pinned messages panel. (#627)
- Building the frontend image from a clean checkout failed because the lockfile pinned packages newer than the repo's 3-day minimum release age. Those pins are back on the versions 0.8.0 shipped with. (#630)

### Upgrade notes

- **Back up your database, then migrate as usual.** The migrations apply on backend start, or through the Helm migration job. The concurrent index build is slower than a normal one on a large message table, but it doesn't block the chat while it runs.
- **If the index build is interrupted** (a cancelled deploy, a restart), it leaves an invalid index and marks the migration failed, which blocks the next deploy. Drop the index (`DROP INDEX CONCURRENTLY IF EXISTS "Message_authorId_clientNonce_key";`), mark the migration rolled back (`pnpm exec prisma migrate resolve --rolled-back 20261105200100_message_client_nonce_index`), then deploy again.
- **Bots and third-party clients** that send over REST should expect timeouts and slow mode to apply. They can read `errorCode` to tell a refusal from a failure.

## [0.8.0] - 2026-11-10

A security release. An audit found authorization gaps across roles, members, invites, messages, voice and direct messages, including ways for a moderator or user manager to gain admin or owner rights. **Upgrade as soon as you can.**

### ⚠️ Breaking changes / upgrade checklist

Check these before upgrading. Each one is covered in full under **Upgrade notes** below. There are no new environment variables.

- **One database migration**, which adds a nullable `RefreshToken.clientType` column. Existing rows and sessions are unchanged.
- **Role changes now follow a rank rule.** Below the owner, people can only act on roles and members ranked below their own highest role, and can only grant actions they hold. Some delegations your community relies on may now be refused.
- **Custom roles need `CAPTURE_REPLAY` to capture replays**, now also when using an existing recording, so roles without it lose the feature.
- **Approving a desktop sign-in now asks for the account password**, and other sessions are told about it.
- **User search is narrower.** Without `READ_USER`, it finds people you share a community with, or an exact username.
- **Blocks now stop direct messages**, and instance owners no longer get call access to DMs they aren't in.
- **Editing a message now takes what sending one takes.** Authors can't edit or add attachments after being removed, banned or timed out, in a channel where they can no longer post (such as one later switched to announcements), or in a DM they left or are blocked in. Deleting your own message still works.
- **Server mutes follow the rank rule.** Moderators can only mute or unmute people ranked below them, and never an instance owner. The voice menu may still offer the action, in which case the click does nothing.
- **Requests the API used to accept are now refused**, such as a message with both or neither of a channel and a DM group, attachments that aren't the author's own, and malformed message spans. Third-party clients and bots may need changes.

### Security

- **Role and permission escalation** — Moderators and holders of user or role management rights could give themselves higher roles, strip or edit roles above their own, or grant actions they didn't hold, up to Community Admin, Instance Admin and owner. Changes now require a higher rank and only grant what the actor holds. Only an owner can grant or remove the owner role, and the last owner can't be demoted. Roles can't be assigned to non-members or banned users, or across community and instance scope.
- **Managing other accounts** — Resetting a password, banning, unbanning or deleting a user is now refused, below full Instance Admin, when the target holds any instance permission the actor lacks. Otherwise a password reset could be used to become an admin.
- **Removing members and lifting timeouts or bans** — `DELETE_MEMBER` now follows the same rank rule and audit log entry as a kick, on community and private channel routes. Moderators can't lift their own timeout or ban, or one set by a higher rank. Removal and leaving now end voice access and remove the user from alias groups.
- **Messages and attachments** — Messages must have exactly one target, and edits are limited to content. Losing access to a channel or DM now also ends editing your old messages there, and a message a moderator removed can't be edited. Attachments must be the author's own files. Spans are validated and can't set their own IDs or positions, and the thread reply body is now validated at all. Moderator-removed messages are now hidden on every read path, including notifications, socket events and attachment downloads, from readers who can't moderate them.
- **File uploads** — Uploads and image updates now check ownership of the resource they attach to.
- **Invites** — Creating an invite now requires `CREATE_INVITE` in each target community, or instance-wide authority. The unauthenticated invite lookup returns only what the join screen shows, and only for a code that can still be used.
- **Channels** — Reordering is limited to channels of the authorized community. Making a private channel public is refused over members ranked at or above the actor.
- **Direct messages** — The 1:1 lookup could return a group someone had left, exposing another group's last message; it now needs exactly those two members. Blocks stop new DMs and group additions. DM mentions and thread notifications are limited to current members.
- **Voice and replays** — Replays are limited to the authorized channel's room and the caller's own tracks. Someone who has lost access is removed from the room when they join, and leaving a DM group ends their part in its call. Token names come from the account, not the request. A server mute now holds across rejoins until it is lifted, and setting or lifting one requires outranking the target. Instance owners can't get a channel token for a DM room. Clips count against the storage quota.
- **Server-side requests** — The link preview address blocklist now covers all IANA special-purpose ranges, including IPv4-embedding IPv6 forms. Push endpoints must be https on the default port at a public host name, also checked at connection time.
- **Account sessions** — Approving a desktop sign-in requires the password, so a session alone, or script running in the page, can't approve a device. Banning a user, resetting a password or signing out everywhere else now deletes the user's push subscriptions. The device you signed out the others from subscribes again by itself.
- **Dependency advisories** — Updated `body-parser` (CVE-2026-111181), `multer` (CVE-2026-113872) and `undici` (CVE-2026-109383, CVE-2026-109829, CVE-2026-109869, CVE-2026-87018) to patched releases, clearing HIGH advisories.
- **User data** — User search was the whole directory with an uncapped limit, and its community filter revealed membership of communities the caller wasn't in. Signup no longer reports taken usernames or emails before checking the invite.
- **Resource limits** — Page sizes are capped: moderation logs and the admin community list at 100, member and user search at 50.

### Added

- `GET /push/subscriptions` and `DELETE /push/subscriptions/:id`, to list and revoke your own push subscriptions.
- A documented client contract for sign-in and refresh: the `X-Client-Type`, `X-Device-Id` and `X-Device-Name` headers. See `docs-site/docs/architecture/auth-clients.md`. Sessions store the client type.

### Changed

- Refresh now answers according to how the token was presented: a cookie gets cookies, and a body token gets a body token. An invalid body token gets a 401 with no fallback to the cookie. Electron builds from before the header are still recognised.
- Lifting a server mute gives the microphone back, and the user unmutes themselves.
- The invite dialogs only pre-select communities you can invite to, so Invite Managers can still create invites.
- Smaller desktop app: the AppImage goes from 152 to 122 MiB, the .deb from 115 to 97 MiB and the .rpm from 101 to 87 MiB, because renderer packages already bundled by Vite are no longer packaged again.

### Fixed

- Lifting a server mute could answer 500 and leave the user muted.
- Clearing a channel no longer broadcasts a message that was removed.
- Malformed message spans now get a 400 rather than a 500.

### Upgrade notes

- **Back up your database, then migrate as usual.** The migration only adds a nullable column. It applies on backend start, or through the Helm migration job, as before.
- **Review your roles.** Check that custom roles which should capture replays have `CAPTURE_REPLAY`, and that your role order reflects who may manage whom, since rank now decides it.
- **Check for past misuse.** The audit gaps were present in earlier releases, so changes made through them remain in your data after you upgrade. Look through your admins and role holders, and run the read-only check `scripts/security/0.8.0-data-check.sql` with `psql -f`. A clean result means no evidence was found, not proof that nothing happened. Role changes have no audit log, so a member who gave themselves a role can't be detected this way.
- **Storage use for clips.** Existing clips are not counted against quotas until an admin recalculates a user's storage. Deleting an older clip before then can under-report usage until that recalculation.
- **Third-party clients and bots** should check their message, span and attachment requests against the new validation.

## [0.7.0] - 2026-10-23

### ⚠️ Breaking changes / upgrade checklist

Check these before upgrading. Each one is covered in full under **Upgrade notes** below. **There are no database migrations in this release**, and no new environment variables.

- **Every frontend response now carries a Content-Security-Policy and `X-Frame-Options`.** nginx used to drop all of the security headers from `index.html` and the static assets, so the CSP never applied and any site could frame the app. The policy now applies, with scripts limited to the app's own files (no inline scripts or `eval`) and framing limited to the app's own origin. If you embed the app in an iframe on another origin, or a reverse proxy injects inline scripts into the page, the browser will block it. (#598)
- **The bundled LiveKit images are pinned to `livekit/livekit-server:v1.13.7` and `livekit/egress:v1.14.1`** in the Compose files and the docs, instead of `latest`. If you copied an older `:latest` example, pin the same tags: a floating tag can move your instance to a release this one was never tested against. (#591)
- **The Helm chart no longer has `livekit.webhookSecret` (env `LIVEKIT_WEBHOOK_SECRET`).** Nothing read it: webhooks are verified with the LiveKit API key and secret. Remove it from your values if you set it; the chart ignores the key. (#591)
- **The backend rejects compressed request bodies with 415.** A request body sent with `Content-Encoding: gzip`, `deflate` or `br` is refused before it is decoded, as defense in depth for CVE-2026-111497. The app's clients never compress request bodies; a custom client or a proxy that does must stop. (#611)
- **The production Node runtime is 24.22.1**, pinned in the backend image and in the frontend image's builder so a rebuild can never fall back to a vulnerable release. (#611)
- **The desktop app still bundles Node 24.22.0 (Electron 44.9.3)**, because no Electron release ships Node 24.22.1 yet. Its exposure is lower, since Chromium's network stack decodes web responses; a desktop bump follows once Electron ships the fixed Node. (#611)

### Security

- **Node2Shell (CVE-2026-111497)** — An out-of-bounds write in Node.js's Brotli decoder. The production backend image now runs Node 24.22.1, pinned in `backend/Dockerfile.prod` (builder and runtime) and `frontend/Dockerfile.prod`'s builder so a rebuild can never fall back to a vulnerable release. As defense in depth, the backend's JSON and urlencoded body parsers now use `inflate: false`, so a request with `Content-Encoding: gzip`, `deflate` or `br` is rejected with 415 before any decoding; clients never send compressed request bodies. The desktop app moves to Electron 44.9.3, which still bundles Node 24.22.0 — desktop exposure is lower because Chromium's network stack decodes web responses, and a follow-up bump is planned once Electron ships the fixed Node. (#611)
- **The app page had no clickjacking protection and no Content Security Policy** — The production frontend image declared `X-Frame-Options`, a CSP and the other security headers, but nginx dropped all of them from every location that sets its own headers, which included `index.html` and the static assets. Any site could frame the app, and the CSP never applied. Every response now carries the headers, the CSP gains `frame-ancestors 'self'` and `base-uri 'self'`, and scripts are limited to the app's own files (no inline scripts or `eval`). The policy also allows `blob:` images and `blob:` workers, which avatars, image attachments and replay previews use. (#598)
- **Dependency advisories** — pnpm overrides move `handlebars` to 4.7.10, `shell-quote` to 1.12.0 and `brace-expansion` 1.x to 1.1.21, clearing three critical, two high and two medium Dependabot alerts. Three other alerts have no patched release upstream; all are build-time only and none reaches the backend runtime or the frontend bundle. (#586)

### Added

- **Actionable voice failure notices** — A failed join now shows one dismissible notice where the voice bar would be, instead of a generic "Failed to join voice channel" toast, and says what failed: unreachable media ports (UDP blocked, with a pointer to the TURN fallback), an unreachable voice server, no permission to connect, a channel that was deleted, an expired session, or a server error. Messages that can succeed on a later attempt offer **Retry**. Calls that end on their own get the same notice with their reason — joined from another device, removed, room closed, access lost, channel gone, session expired, or reconnect failed (with Retry, which rejoins the call that dropped). (#596)
- **Voice diagnostics** — Export diagnostics now includes the last 20 join attempts (time, channel, duration, outcome, error class) and an ICE summary taken from a successful join: the selected candidate pair with local and remote type (host, server-reflexive, peer-reflexive, relay), protocol, relay protocol UDP/TCP/TLS, the local candidate types gathered, and whether TURN was offered. The desktop app now writes a log file in its default location (`~/.config/<app>/logs/main.log` on Linux), with every join failure plus system resume and unlock events. Failed joins also go to the new `POST /api/voice/diagnostics/join-failure`: authenticated, limited to 3 a minute per user, logged with the user id, and stored nowhere. Clients report at most one failure a minute. (#596)
- **Sign in with browser on the desktop app** — The desktop sign-in screen offers **Sign in with browser**: the app opens your instance's sign-in page in the default browser, so your password manager and existing browser session work, then hands the sign-in back to the app through a loopback redirect (OAuth 2.0 authorization code with PKCE, the flow for native apps). The password form stays below it. The resulting session is listed in Settings → Sessions and can be revoked like any other, and the app can switch servers from the sign-in screen. Older servers don't advertise support, so new apps hide the button there. (#597)
- **Home summarises what needs you** — Home now lists the channels where you were mentioned, the DMs with unread messages (newest first, with a preview) and the voice channels people are in across your communities; each row links to its conversation. With none of the three, a single "all caught up" card. Someone in no community gets one next step: create a community, or ask an admin to add them and message someone. The invite card is smaller, dismissible per browser, and only shown to users who can create invites. (#592)
- **Keyboard navigation** — Alt+Up/Down moves to the previous or next text channel (or DM in the DM view), Alt+Shift+Up/Down to the previous or next unread item in the current list, Esc closes an open thread, pins or search panel and otherwise marks the conversation read, Up in an empty composer edits your last message, and Ctrl+/ (Cmd+/ on Mac) opens a shortcut sheet that is also in the rail's account menu. A screen-reader announcer says where navigation landed. Alt+Shift+Up/Down can be taken by the OS keyboard-layout switch on Windows and Linux with several layouts enabled; Alt+Up/Down is unaffected. (#599)

### Changed

- **The desktop app bar is replaced by rail navigation** — On desktop, Direct Messages, the notification inbox (bell with the unread badge, 99+ above that), the scrolling community list and your avatar move into a rail that expands into a 160px labelled list. The avatar opens an account menu with Profile, Admin (owner or `READ_INSTANCE_INVITE`), Settings, the theme switch, Keyboard shortcuts and "Log out…", which now asks for confirmation. The theme switch in the old app bar never rendered and is gone. The rail stops above the voice bar in a call. Phone and tablet keep their app bars. (#583)
- **One layout system for desktop pages** — Notifications, Friends, Profile, Settings, Profile edit, Community settings and Admin share page shells instead of each choosing its own width: a list shell up to 960px, and a form shell pairing a 220px sticky section nav with a 680px column (a 960px one for table sections), which turns the nav into tabs above the column below 940px. User settings become one scrolling page with a nav that follows the section you are reading, and community settings turn their nine tabs into that nav, with real tab semantics for screen readers. Notification settings get a sticky save bar that appears only while there are unsaved changes, with Reset, instead of an inline Save button. Phone and tablet render as before. (#584)
- **Wide screens are used** — Home, Friends, Notifications, Profile, Settings and Admin no longer sit in a left-aligned 960px column on large screens: Home grows to 1600px with mentions and unread DMs side by side and Invite/Download in a side column, Friends gains a side panel with an inline add-friend form and pending requests, the notification feed is a centred 800px column, profiles go to 1200px with a fixed-aspect banner and a clip grid that fills the library, and the admin dashboard goes to 1600px with its tiles in one row of six. Settings keep their nav and column centred, and community members show "Joined <date>" from 800px. Every breakpoint follows the shell's own width, so a narrow Electron window and the expanded rail behave. Phone and tablet don't change. (#600)
- **Chat type scale and a message width cap** — The theme gains four chat type roles for message text, list names, metadata and section labels, and every hard-coded font size in the UI now uses a scale or icon token, so nothing renders below 11px. Message text stops at 80 characters (about 720px) and stays left-aligned under the avatar; code blocks keep their lines and may grow to 120 characters, scroll sideways rather than break, and stay within the column. (#582)
- **Desktop polish** — The message right-click menu gains a quick-reaction row and a fixed order (Reply, Thread, React, Edit, Pin, Copy, then Delete last in the error colour), shared with the phone action sheet. The unread marker is a pill flush with the sidebar edge that grows for the selected channel, the notification settings page shows a skeleton instead of a spinner, and the composer's reply quote is one muted line, its pending-file chips neutral, and the draft input is capped at 40% of the chat column before it scrolls. (#588)
- **Voice UI pass** — Clicking a voice channel on desktop now opens a pre-join screen with the channel name, who is inside, and **Join voice** / **Join muted**; without the speak permission it becomes a single **Join to listen**, and without connect permission it explains why. Tiles tint from each user's name, show a speaking ring and only unusual states (self-mute, server-mute, deafened), and a solo call gets a link to the channel. The floating call card docks inside the message column above the composer, off the member list and the docked panels, and remembers its place per window size. The voice bar groups mic and deafen, camera and share, then replay, soundboard, call view and settings, shows connection quality instead of a static "Connected" pill, and calls the tile toggle **Open call view**. (#580)
- **Actionable admin dashboard** — The admin dashboard leads with what needs attention, each item linking to where you fix it: the server disk at 80% (error at 90%), users over quota, storage stats that fail to load (with Try again), and voice/video being unconfigured (with the setup docs). With nothing wrong it says so in one line. The totals below become neutral tiles that link to their pages, counts above a million are compact, and the users and storage pages accept `?status=banned|active` and `?minPercent=` deep links. Storage and server become one compact panel, and the page loads with tiles rather than a spinner. (#593)
- **LiveKit documentation** — The docs gain a Kubernetes LiveKit networking section (UDP 7882 mux, TCP 7881 fallback, TURN/TLS on 443 as the last resort, `externalTrafficPolicy: Local` or `hostNetwork`, the startup-only `use_external_ip` discovery, and a "test your fallback" checklist), the exact ports to forward for the TURN relay, and a note that LiveKit's `webhook.urls` must point at the backend. (#591)
- **Test coverage and minimums** — Ladle stories and fixtures no longer count towards coverage (they never ship), the frontend minimums are enforced once on the merged shards (now lines 75, statements 74, branches 70, functions 69) and the backend thresholds rise to 82/81/78/82. 102 new behaviour tests cover DirectMessage, Moderation, Profile and users, lifting those areas from 15–44% to 89–100%. (#608, #609, #610)
- **Story and review tooling** — Screen stories that open a DM conversation now seed it as read, so the rail's unread badge stops varying between captures (#587); the rail's Copilot review comments were also addressed (#585). The Dockerised E2E, UI review and media tooling use Playwright 1.64.0 again, matching `@playwright/test`, and CI now fails if an image or driver pin drifts from the lockfile (#614).
- **Dependencies** — Routine updates: 15 development and 6 production packages, another 5 development and 15 production packages, including NestJS 12.1.3, BullMQ 6.3.15, nodemailer 10.1.1, React 19.3.1, Playwright 1.64 and Electron 44.7.0 (later moved to 44.9.3 by the security fix). Express 5.3.0 also brings the patched `qs`, closing CVE-2026-2391 and two related advisories. (#581, #601, #602, #606)

### Fixed

- **Voice reconnect and hang-up** — A call that dropped could stay unrejoinable for minutes. After LiveKit's own reconnect gives up, the client now retries on a 1, 2, 5, 10, then 30 second backoff (11 attempts, about four minutes), waiting for a connection and a visible window before each without using up an attempt, and skipping the wait when the app comes back to the foreground or the desktop wakes from sleep. A definitive answer stops at once with its own reason (access lost, channel not found, session expired) and two devices on one account no longer kick each other out of the call in a loop. Rejoining no longer drops presence, plays sounds or stops replay egress; a dead room stops refreshing presence so others don't see a ghost; hanging up and leaving during "Connecting…" are immediate, and a double click on a channel row starts one join. (#594)
- **Presence after a rejoin** — A delayed `participant_left` from an older session could remove a user who had already rejoined (a resync, or a second device taking over the identity). The event now carries the participant's session id, and a leave from a different session is ignored. Calls to LiveKit's room service also time out after 5 seconds, so a hung LiveKit API can't stall presence handling or trigger webhook retries. (#590)
- **The incoming-call banner covered the DM header** — Since the desktop app bar was removed, the ringing banner sat on top of the page header, so **Start voice call** and the top of the rail could not be clicked while a DM call rang. The banner now reserves its height on desktop and the content area and rail start below it, as they already did on phone and tablet. (#595)
- **Error toasts showed generic text** — `getErrorMessage` ignored the shape the generated API client throws, so failures read "Failed to delete clip" instead of the server's reason. It now reads the server's `message` and joins validation-message arrays, across all callers. (#609)
- **Admin dashboard details** — A quota warning was nearly invisible at 15% opacity, a failed storage fetch made the section disappear silently, and the theme painted usage bars in the accent colour so warning and error colours never showed. (#593)

### Upgrade notes

- **Database.** No migrations in this release: the new endpoint stores nothing, and the presence change uses the existing Redis presence document. Nothing to run.
- **Content-Security-Policy and framing.** The policy lives in `frontend/nginx.conf` and applies to the frontend image. It allows only the app's own scripts, its own origin in a frame, and a `base-uri` of the app's own origin; styles stay inline-friendly because MUI injects them. Images and workers may come from `blob:` (authenticated avatars, attachments, replay previews) and connections anywhere over `http(s)`/`ws(s)`, so a LiveKit server on another host needs no change. **Affected:** anyone who frames the app on another origin (it will now be blocked) or whose reverse proxy injects inline scripts into the page (they won't run). Custom frontend images that replace `nginx.conf` must carry the headers themselves, and an nginx older than 1.29.3 fails `nginx -t` rather than starting without them.
- **LiveKit images.** The Compose files and the docs now pin `livekit/livekit-server:v1.13.7` and `livekit/egress:v1.14.1`, the versions the dev stack and the voice E2E suite run. If your Compose file or deployment copied an older `:latest`, pin these tags, then bump deliberately and retest voice. See [Docker Compose](https://docs.semaphorechat.app/installation/docker-compose/) and [Kubernetes](https://docs.semaphorechat.app/installation/kubernetes/#livekit).
- **Helm `livekit.webhookSecret`.** The value and the `LIVEKIT_WEBHOOK_SECRET` env var it rendered are gone; nothing read them, and webhooks are verified with the LiveKit API key and secret. Remove the key from your values file. Configure the webhook URL on LiveKit itself, pointing at `/api/livekit/webhook`.
- **Compressed request bodies.** The backend answers 415 to request bodies sent with `Content-Encoding: gzip`, `deflate` or `br`. The app and LiveKit webhooks send uncompressed JSON, so nothing in the stack is affected; only a custom integration that compresses request bodies must stop.
- **Node and Electron.** The server images run Node 24.22.1, pinned in both Dockerfiles; nothing to do beyond using the published images. The desktop app moves to Electron 44.9.3 but still bundles Node 24.22.0, which has the same Brotli flaw. Exposure is lower because Chromium's network stack decodes web responses, but the desktop app should be updated again when Electron ships Node 24.22.1+.

## [0.6.0] - 2026-10-05

### ⚠️ Breaking changes / upgrade checklist

Check these before upgrading. Each one is covered in full under **Upgrade notes** below. **Back up the database first:** four new migrations run automatically when the new backend starts.

- **Four new database migrations.** `refresh_token_device_id`, `rbac_actions_channel_permissions`, `channel_permission_overwrites` and `channel_mention_spans`. They run automatically (the Helm pre-upgrade job, or the backend entrypoint under Docker Compose). The permission migration backfills existing roles so nobody loses an ability: `CREATE_MESSAGE` also gains `ATTACH_FILES`; `JOIN_CHANNEL` also gains `SPEAK`, `VIDEO` and `SCREEN_SHARE`; `UPDATE_CHANNEL` also gains `MANAGE_CHANNEL_PERMISSIONS` and `MANAGE_WEBHOOKS`. An upgrade test from 0.5.0 confirmed the backfill.
- **LiveKit server 1.7 or newer is required.** Voice access revocation on ban, deletion, password change and logout relies on participant attributes, which older servers don't support. The bundled Docker Compose and Helm `latest` images qualify; only an instance pinning an older LiveKit is affected.
- **LiveKit webhooks must reach the backend** at `/api/livekit/webhook`. Voice presence, replay egress events and the voice-access safety net depend on them. Before #561 the backend rejected every webhook with a 400, so many instances have never received one; check your LiveKit `webhook.urls` and `api_key`.
- **Moderators gain channel-permission and webhook management.** Any role that had `UPDATE_CHANNEL` is backfilled with `MANAGE_CHANNEL_PERMISSIONS` and `MANAGE_WEBHOOKS`, so moderators can manage channel permissions and webhooks. Remove those two permissions from the role after upgrading if that isn't wanted.
- **Message edit and delete rules changed** (security fix #571). Only the author can edit a message or add attachments to it; deleting someone else's message needs `DELETE_ANY_MESSAGE` (or the instance owner). Moderators can no longer edit other users' messages.
- **New optional `WS_CONNECTION_RATE_LIMIT`** setting (default `10`): the WebSocket connections allowed per client address per minute.
- **Sessions are replaced per install, not per device name** (#564). Signing in again replaces only the session of the same browser install (matched by a per-install device id), instead of every session reporting the same device name.

### Security

- **Any member could edit or delete anyone's message** — A plain member could edit, delete or add attachments to another user's message, and could delete the owner's. The ownership guard fell back to the permission guard for non-authors, which returned true when a route required no action. It no longer falls back: only the author can edit a message or add attachments, and deleting someone else's needs `DELETE_ANY_MESSAGE` on the message (or the instance owner). Moderators can still delete, as before, but no longer edit. Found by the security review of the channel-permissions work. (#571)
- **Private channel names were visible to everyone** — A private channel you couldn't view still leaked through the channel list, mentions, search, unread counts, notifications, socket rooms, files and channel events. All of those now go through one visibility service, and search, notifications and mentions show a hidden channel as `#private-channel`. (#570, #572)
- **Voice access is revoked when it should be** — LiveKit tokens last an hour and can't be invalidated, so a banned, deleted or password-changed user could rejoin voice with the token they already had, and logout or session revocation left voice untouched. Voice is now ended for the user everywhere on ban, account deletion and password change, and for the affected session on logout and session revocation (their other devices stay in their calls). Someone who loses access to a channel while connected is removed from the call, and a timeout that expires mid-call restores voice instead of leaving the user listen-only. (#552, #561, #576)
- **False session revocations, and a WebSocket limit shared behind a proxy** — A refresh whose client went away mid-request could store the rotated token without the client's address, so the re-presented token read as stolen and ended the session. The address is now recorded as the request arrives. The WebSocket connection limit also keyed on the socket's raw address, so behind a reverse proxy all users shared one bucket (10 connections a minute in total, per backend instance); it now follows `TRUST_PROXY` and `X-Forwarded-For` like the HTTP rate limits. (#568)
- **Same-second sign-in after a password reset, and sessions of one install** — A sign-in later in the same second as a password reset got a token that was already revoked; the cutoff is now compared with millisecond precision. A fresh sign-in also deleted every session with the same device name (two desktop windows or browser profiles signed each other out) and didn't revoke the sessions it deleted — their access tokens and voice kept working. Sessions are now matched by a per-install device id and revoked in full, including their tokens, sockets and voice. (#564, #565)
- **Container vulnerability patches** — `pcre2` in the frontend and backend images and `engine.io` in the backend, clearing new HIGH advisories that failed the image scans. (#553)

### Added

- **Channel permission presets** — Channel settings gain a Permissions tab for anyone who can manage channel permissions: Normal, Read-only and Announcement presets, a "roles that can post" picker (higher roles are kept automatically so a preset never locks them out), a "members can attach files" switch and the Private switch, which moved here from General. In a read-only channel the message box says who can post, and thread replies, reactions and attachments follow the same rules. Separately, the voice microphone, camera, screen share and push-to-talk controls follow each channel's speak, video and screen-share permissions, with a tooltip explaining why (for example when a timeout ends). Announcement channels show a megaphone in the sidebar, and a per-channel permissions endpoint drives all of it. (#570, #572)
- **Working `#channel` mentions** — Writing `#channel-name` in a message links to that channel (there's no `#` autocomplete yet). The mention is kept only if the author can see the channel, its name is never stored, and each reader sees the name from their own visible list — or `#private-channel` if they can't view it. (#572)
- **Uncapped screen share and higher-quality voice** — Screen sharing was silently capped at 2.5 Mbps and 15 fps whatever you picked. It now captures at the chosen resolution and frame rate, up to 4K60, with simulcast layers so a weak connection or a small tile falls back to a lower one instead of stalling. A new Microphone quality setting (Standard 48 kbps, High 96 kbps — the new default, Music 128 kbps) applies on the next join, and screen-share audio goes out at stereo 128 kbps. (#566)
- **Docked threads, pins and search on desktop** — At 1200 px and wider, in the browser or the desktop app, threads, pinned messages and search open in a fixed panel beside the conversation instead of a modal drawer, so you can keep reading, scrolling and replying in the channel. The panel replaces the member list while it's open, opening another swaps the content, and clicking a result keeps it open. Phone, tablet and narrow desktop windows are unchanged. (#575)
- **Full-page error states and opening the last channel** — A community that doesn't exist or that you can't access, and failures loading the channel list, a profile or the admin dashboard, now show a proper full-page error (with Retry for server faults and Go home) instead of raw text in a corner. Opening a community takes you to the channel you last visited there, or its first text channel, instead of a "Select a channel" placeholder. (#569)
- **TURN behind a reverse proxy** — New documentation for self-hosters whose reverse proxy already owns port 443: SNI routing to LiveKit's TURN/TLS port, a pinned relay port range, the ports to open and how to verify with Trickle ICE. Linked from the Docker Compose, Kubernetes and WebSocket troubleshooting pages. (#555)

### Changed

- **Desktop quick wins** — Update and install toasts follow the theme and sit bottom-left on desktop instead of covering the last message or the composer; the composer placeholder is a short `Message #channel`; a channel's notification button has its own icon instead of a second bell; group DM titles match between the list and the header; the profile page shows a loading skeleton; and members opening the admin dashboard see a permission message instead of a server error. (#569)
- **RustFS replaces MinIO for development and CI S3** — MinIO stopped publishing the images the dev S3 profile and the CI test job used, so both now run RustFS instead. Self-hosters can still point Semaphore Chat at any S3-compatible storage, including MinIO; only the images we run changed. (#550)
- **livekit-client is pinned to 2.22.3** — The version carries our reconnect patch (#556), so Dependabot no longer bumps it. Advisories against it still appear in the audit check; see `patches/README.md` for how to move it. (#557)
- **Dependencies** — Routine updates: MSW 3, globals 17, 13 production and 12 development package bumps, and 11 more production packages. (#545, #558, #559, #560, #573)

### Fixed

- **Voice reconnect lost audio** — After a full reconnect (a network blip, a laptop waking from sleep) the client stayed connected but heard nobody: livekit-client put the re-subscribed tracks into an event buffer that was never flushed again. Semaphore Chat now ships a patch that makes the room wait for the engine to finish reconnecting. "Reconnecting…" shows about two seconds longer; a test fails without the patch. (#556)
- **Linux desktop kept your sign-in in plain text** — On Hyprland, Sway, i3 and other desktops Chromium doesn't recognise, Chromium used its unencrypted `basic` store even when gnome-keyring or KeePassXC was running, and the app showed the "secure storage unavailable" warning. The desktop app now detects a running Secret Service and asks Chromium for the keyring; KDE keeps KWallet and a system without a keyring is unchanged. Existing sign-ins migrate on the next refresh without signing anyone out. (#551)
- **LiveKit webhooks were silently rejected** — The backend only parsed `application/json`, while LiveKit posts `application/webhook+json`, so the body was empty and every webhook returned 400 before it reached the handler; LiveKit also sends some numbers as strings, which validation rejected. Both are fixed, so voice presence, replay egress events and the voice-access safety net now run. (#561)
- **Signed in again after a password reset** — A sign-in in the same second as a password reset no longer receives an already-revoked token. (#565)
- **Read-only notice updates live** — When an admin changed a channel's preset while a member had it open, the member saw a generic "You can't send messages" until a reload instead of the read-only notice naming who can post. It now updates immediately. Release smoke E2E specs for this release's features (landing, error pages, presets, hidden private channels, docked panel, mentions, message authz) were added alongside. (#577)
- **Moderator mute of someone not in the call** — Returned a server error (500); it now answers 404 "Participant is not in this voice channel". The real-LiveKit voice test suite was also fixed and extended for this release. (#579)
- **Voice restored when a timeout expires** — A timeout that expired while you were in a call left you listen-only until you rejoined; it now restores your speaking, video and screen share. (#576)
- **Helm and docs image names** — The chart defaulted to nonexistent `ghcr.io/user/semaphore-backend` and `-frontend` images. Both now default to the published `ghcr.io/semaphore-chat/semaphore-chat-backend` and `-frontend`, and the docs' OCI chart path, local build context and tag list were corrected to match. (#548)
- **WebSocket connection limit behind a reverse proxy** — The limit of 10 WebSocket connections per minute applied to the proxy's address, so behind a reverse proxy all users together could open only 10 a minute per backend instance (e.g. reconnecting after a restart). It now applies per client address, taken from `X-Forwarded-For` as `TRUST_PROXY` allows, like the HTTP rate limits. The new `WS_CONNECTION_RATE_LIMIT` setting changes the limit. (#568)
- **Signed out after a token refresh the client abandoned** — A token refresh whose client went away mid-request (a page reload, a dropped connection) could store the rotated token without the client's IP address. When the client presented its token again, the refresh then read as a stolen token and ended the session. The client address is now taken when the request arrives. Seen in the voice E2E runs (`NODE_ENV=test`); production instances were mostly protected by the HTTP rate limiter, which reads the address first. (#568)

### Upgrade notes

- **Database.** Back up the database, then upgrade as usual: the four migrations (`refresh_token_device_id`, `rbac_actions_channel_permissions`, `channel_permission_overwrites`, `channel_mention_spans`) run automatically, through the Helm pre-upgrade Job or the backend entrypoint under Docker Compose. `rbac_actions_channel_permissions` adds the new permission values and `channel_permission_overwrites` backfills every existing role so it keeps every ability it had: roles with `CREATE_MESSAGE` also get `ATTACH_FILES`, roles with `JOIN_CHANNEL` also get `SPEAK`, `VIDEO` and `SCREEN_SHARE`, and roles with `UPDATE_CHANNEL` also get `MANAGE_CHANNEL_PERMISSIONS` and `MANAGE_WEBHOOKS`. An upgrade test from 0.5.0 confirmed no role loses an action. **If you hand out channel permissions to moderators, remember the last group:** anyone with `UPDATE_CHANNEL` can now also edit channel permissions and webhooks. Remove `MANAGE_CHANNEL_PERMISSIONS` and/or `MANAGE_WEBHOOKS` from those roles after upgrading if you'd rather they didn't.
- **LiveKit server 1.7 or newer.** LiveKit must support participant attributes, which the new voice-access revocation uses. LiveKit Cloud always satisfies this, and the bundled Docker Compose and Helm chart default to `latest`, so only an instance pinning an old `livekit/livekit-server` tag needs to move. See [Connecting your LiveKit server](https://docs.semaphorechat.app/installation/docker-compose/#connecting-your-livekit-server), the [Kubernetes LiveKit section](https://docs.semaphorechat.app/installation/kubernetes/#livekit) and the [configuration reference](https://docs.semaphorechat.app/installation/configuration/).
- **LiveKit webhooks.** Point LiveKit at the backend, with an `api_key` matching the key the backend uses to sign tokens:

  ```yaml
  webhook:
    api_key: ${LIVEKIT_API_KEY}
    urls:
      - http://backend:3000/api/livekit/webhook
  ```

  In Docker Compose the API key is `${LIVEKIT_API_KEY}` and the URL points at the Compose-network `backend` service, as above; with LiveKit outside the stack use `https://your-domain.com/api/livekit/webhook`. This is what feeds voice presence, replay egress events and the safety net that removes a participant whose access was revoked. Before #561 the backend answered every webhook with a 400, so if you never configured them, now is the time: the Compose files and the docs already contain this block ([Docker Compose](https://docs.semaphorechat.app/installation/docker-compose/), [Kubernetes](https://docs.semaphorechat.app/installation/kubernetes/#livekit), [configuration](https://docs.semaphorechat.app/installation/configuration/)).
- **Message edit and delete rules.** Only the author can edit a message or add attachments to it, and deleting someone else's message needs `DELETE_ANY_MESSAGE` (or the instance owner). Moderators who relied on editing other users' messages lose that; they can still delete. No configuration is needed, and no other role changes.
- **`WS_CONNECTION_RATE_LIMIT`.** Optional, default `10`: WebSocket connections per client address per minute, per backend instance. Behind a reverse proxy set `TRUST_PROXY` correctly so the limit follows `X-Forwarded-For`, as the HTTP limits do; raise it if a large NAT or a test harness legitimately opens many connections from one address.
- **Sessions.** Signing in again now replaces only the session of the same install, matched by a device id the client keeps in `localStorage` and sends as `X-Device-Id` on auth requests. Older clients that don't send one are never deduped. Replaced sessions are revoked in full, so the tab or window that was signed out loses its socket and its voice connection; users with two browser profiles or two desktop installs keep both sessions.

## [0.5.0] - 2026-09-28

### ⚠️ Breaking changes

Check these before upgrading. Each one is covered in full under **Upgrade notes** below. **Desktop users on Linux .deb/.rpm 0.4.2–0.4.3 must install 0.5.0 by hand once** (see Desktop app). Nobody is signed out by the upgrade itself, and there are no new database migrations and no new, renamed or removed environment variables or Helm values.

- **Redis 6 or newer is required.** Affected: instances with an external Redis 5 or older, where the backend won't start. Upgrade Redis first. The bundled Redis in Docker Compose and the Helm chart is fine.
- **Docker Compose publishes the backend on `127.0.0.1:3000` only.** Affected: a reverse proxy on another host that points at port 3000. Point it at the frontend instead, or run the proxy on the same host.
- **Database SSL now verifies the certificate.** `sslmode=require`, `prefer` and `verify-ca` in `DATABASE_URL` act like `verify-full`. Affected: databases with a self-signed or private-CA certificate, where the backend fails to start. Add `sslrootcert=...`, or use `sslmode=no-verify` to keep the old behaviour.
- **`TRUST_PROXY` must equal the real number of proxy hops.** It now also ties refresh tokens to the client's IP address. Affected: anyone behind a reverse proxy. Check the value (usually `1`), and never use `true`.
- **Custom `backend/Dockerfile.prod` builds.** Copy `backend/prisma.config.ts` into the runtime stage, and drop the Alpine bcrypt rebuild step, which now fails.
- **Database connection pool is now 10 per backend process.** The `connection_limit`, `pool_timeout`, `sslaccept` and `schema` URL parameters are ignored. Affected: instances that tuned the pool through `DATABASE_URL`.

### Added

- **Upload Progress for Attachments** — A message with files now appears in the conversation as soon as you send it, like a text message, with a tile per file showing real upload progress. An upload in progress can be cancelled; a failed one offers Retry and Remove, and removing the last file of a message with no text deletes the message. Uploads keep going if you switch to another conversation. Before, the composer cleared and nothing showed until the upload finished, so a big upload on a slow link looked like a send that had failed. (#541)
- **Video Stage, Float and Dock** — On desktop, the connected voice channel's page shows the video tiles embedded full-size, and every participant gets a tile (camera-off users as avatar, name and speaking ring). In the DM hosting a call, the tiles sit above the chat with a draggable divider. Anywhere else a compact floating card shows the active speaker, or the screen share you're watching; click it to go back to the call, or drag it to a corner to dock it. It remembers where you left it, and "hide video tiles" collapses it to a pill instead of hiding the call. Grid, pin and spotlight choices survive moving between these views. (#443)
- **Mobile Message Search** — Message search now works on phones too. (#447)
- **"Can't reach the server" Screen** — If the server doesn't answer while the app loads, it keeps trying for about 40 seconds and then offers **Try again** and **Sign in again**, instead of a spinner that never ends. (#501)

### Changed

- **Mobile and Tablet Overhaul** — Phone and tablet are no longer a reduced copy of desktop (#447):
  - The phone and tablet channel lists show unread counts, mentions, the lock icon and who is in each voice channel, like desktop.
  - Loading, errors (with Retry) and empty lists are shown as such; a failed load no longer reads "No channels yet".
  - The composer knows your permissions: read-only and timed-out users are told they can't send messages, instead of getting a composer whose messages the server rejects.
  - Consecutive messages from the same author are grouped, with short times and day separators; names stay on one line; notification and DM rows are more compact.
  - The bottom of the screen no longer overlaps: nav, voice bar, composer and toasts stack cleanly and follow the on-screen keyboard. The bottom nav is hidden in a chat.
  - A slimmer touch composer with a "+" sheet, a quoted-reply snippet and an attachment tray. Composer drafts are kept when you switch tabs.
  - Threads open full screen on phones, and Back closes open layers first. A back swipe follows your finger.
  - A compact phone voice bar with a "more" sheet that fits 320 px screens, and a denser tile grid for large calls.
  - Tablets get two columns, sidebar navigation and an overlay member list.
  - The installed app can rotate to landscape (the portrait lock is gone), and the browser's theme colour follows the app theme.
- **Faster First Load** — The voice/video (LiveKit) and replay (hls.js) code now loads only when you join a call or play a clip. The main bundle every visitor downloads drops from about 800 KB to about 325 KB gzipped. (#425)
- **Chat History Loading Indicator** — Loading older or newer messages shows a thin progress bar at the edge of the list instead of placeholder rows that didn't line up with the messages and shifted the list while you scrolled. (#505)
- **Session List** — Each session in Settings is listed under a stable id that doesn't change when its token refreshes. "Last active" can lag by up to a minute. (#501)
- **Prisma 7** — The backend moves from Prisma 6.19 to 7.9.1 (pinned exactly: the `prisma@7.10.0` CLI was published without npm provenance). The database client now connects through node-postgres (`@prisma/adapter-pg`) instead of Prisma's Rust query engine, and the migrate CLI reads the database URL from `backend/prisma.config.ts`.
- **Dependencies** — NestJS 12, Prisma 7.9.1, BullMQ 6, ioredis 6 and node-redis 6, bcrypt 6, nodemailer 10 on the backend; Vite 8, TypeScript 5.9, React 19.3, MUI 7.3.11 and LiveKit client 2.22 on the frontend; `@types/node` 24 to match the Node 24 runtime (unchanged); nginx 1.31 in the frontend image. See the upgrade notes for the ones that affect a running instance.

### Security

- **Signing out ends live connections** — Real-time connections used to be checked only when they connected, so a logout, ban, password reset, revoked session or expired token left the socket open and receiving events. The socket is now tied to its session: logout, revoking a session, a password reset, an instance ban and account deletion end the affected connections at once, across backend replicas, and the old tokens can't reconnect. Revoking a session also revokes its access tokens immediately (before, they stayed valid for up to an hour). Connections renew their token in place before it expires. After a password change, ban or account deletion, the login page says why you were signed out. (#496)
- **Refresh token theft detection** — A refresh token that is presented again after it was rotated now ends the whole session (its access tokens and connections too), not just the token chain. To avoid signing out legitimate users, the same browser re-presenting its token within 30 seconds (tabs refreshing at once, a retry after a lost response) gets the same new token back instead, and only when its IP address and user agent match; anyone else is treated as a thief. Concurrent refreshes no longer fork a session into several live tokens. (#501)
- **Login vs. password reset** — A login that raced a password reset could leave a working session with the old password. It is now refused. (#501)
- **Community and instance bans** — A community ban also removes the user from the community's alias group rooms, and resubscribing can't bring back a community's private channels. An instance ban or account deletion removes the user from the community voice channels they are in, and a banned user's token refresh is refused (an unban restores the session). (#496)
- **Refresh rate limit per token** — `/auth/refresh` is limited per presented token (10/s, 60/min) instead of per IP (4/s, 10/min), so restored tabs or an office behind one NAT address no longer hit it, and an attacker holding an old token only throttles themselves. (#501)
- **Less lock contention in auth** — Logout, login and password reset check or hash passwords and tokens (bcrypt) before taking the per-user lock, so one user's logout no longer stalls their other sessions' refreshes. (#501, #503)
- **Dependency advisories** — Cleared 142 Dependabot alerts with in-range updates and a lockfile refresh (#453), the generated API client's prototype-chain issue (GHSA-hhx9-57xq-r5rw) and build-tool advisories (#455), and 65 Electron and electron-builder alerts (#456). With Electron 44, `extract-zip` (no upstream fix) is gone from the dependency tree. (#542)

### Desktop app

- **Electron 44** — The desktop app moves from Electron 38 to 44 (Chromium 152, Node 24), and electron-builder from 24 to 26. (#456, #542)
- **Screen share refusals no longer error** — When a picked screen or window had gone away, or no sources were available, the refusal threw an unhandled error in the app's main process and a page error in the window. Refusals and a cancelled picker now leave sharing off cleanly. (#542)
- **Desktop layout at every width** — A desktop window narrower than 1200 px switched to the touch tablet layout. The desktop app now always uses the desktop layout; below 1024 px the member list opens from a button in the chat header. (#485)
- **Update notice version** — The "ready to install" notice could read "Version  is ready" if the app reloaded while the update downloaded. It now always shows the version. (#509)
- **Linux .deb/.rpm auto-update fixed** — The updater change shipped in 0.4.2 (to fix `pkexec exited with code 127`) actually stopped .deb and .rpm installs from installing updates: the package manager ran with no arguments and the update ended with `Command pkexec exited with code 1`. It is reverted, and a test now runs the real Linux install path. The original exit code 127 means pkexec couldn't ask for your password (no polkit authentication agent running). **Linux .deb/.rpm users on 0.4.2 or 0.4.3 must install 0.5.0 by hand once** (`sudo dpkg -i semaphore-chat_0.5.0_amd64.deb` or `sudo rpm -U semaphore-chat-0.5.0.x86_64.rpm`); auto-update works again from then on. AppImage and Windows users on 0.4.3 update automatically as usual; Windows users still on 0.4.0–0.4.2 must install once by hand, as described under 0.4.3. (#547)

### Fixed

- **Blank app on update** — In dark mode with "balanced" or "vibrant" intensity, the app went blank whenever an app update was available. (#447)
- **Signed out on a flaky connection** — A failed token refresh during normal use signed you out even on a network error, a 5xx or a 429. It now retries and signs out only when the server refuses the session. An expired or invalid refresh token got a 500 and left the app on "Connecting…" instead of going to the login page. A POST/PATCH/PUT retried after a token refresh failed because its body had already been used. (#501)
- **Unread state** — A conversation whose messages all fit on screen was never marked read, so its unread badge kept coming back. (#477)
- **Message list** — A reaction on the newest message, or an image or link preview finishing loading near the bottom, pushed the row below the fold (#477). The "is typing…" line covered the newest message (#452).
- **Threads on phones** — A thread could open with the first reply cut off under the original message; it now opens at the top. (#483)
- **DM header** — Opening a DM showed "Unknown" (desktop) or a blank title (phone) until it loaded. It shows the name at once, or a placeholder; call buttons wait for the name. (#479)
- **Light theme** — The notification bell in the app bar was white on white (#475), and chip text such as the voice bar's "Connected" was close to invisible. Chips now meet WCAG AA contrast in every theme, accent and intensity (#525).
- **Mobile navigation** — `/profile/:userId` showed your own profile on phone and tablet, and the Friends page highlighted Home instead of Messages. (#447, #484)
- **Broken links and avatars** — Quote previews in DMs and the Friends "Message" button linked to a 404; `?highlight=` links didn't jump to the message when the channel wasn't loaded yet; avatars were broken in notifications, the incoming-call banner and the admin community list. (#447)
- **Large communities** — A "Maximum update depth exceeded" crash in avatar updates with 55+ members. (#447)
- **Notifications** — A long display name squeezed the type label ("Mentioned you", …) down to one letter. The name is truncated instead. (#451)
- **Community settings** — The community name field no longer grabs focus when you open the settings page. (#504)

### Upgrade notes

No new database migrations, and no new, renamed or removed environment variables or Helm values in this release.

- **Redis 6 or newer is required.** The WebSocket adapter's Redis client (node-redis 6) opens every connection with `HELLO 3` and has no fallback, so against Redis 5 or older the backend can't connect its WebSocket adapter at startup. (BullMQ already recommended 6.2+.) The bundled Redis in Docker Compose and the Helm chart is newer; only external Redis servers are affected. Upgrade Redis before upgrading Semaphore Chat.
- **Docker Compose: backend published on `127.0.0.1` only.** `docker-compose.prod.yml` and the Compose examples in the docs now publish the backend as `127.0.0.1:${BACKEND_PORT:-3000}:3000`, because with `TRUST_PROXY=1` a client that reaches port 3000 directly can spoof its IP with an `X-Forwarded-For` header (and ports published by Docker bypass ufw). If you run your own copy of a Compose file, make the same change. **Affected:** setups where something on another host reaches the backend's port 3000, e.g. a reverse proxy on a different machine. Point that proxy at the frontend (which proxies `/api` and `/socket.io` to the backend over the Compose network), or run the proxy on the same host. The frontend container reaches the backend over the Compose network and is unaffected, and so is the Caddy setup, which publishes no backend port. See [Reverse proxy](https://docs.semaphorechat.app/installation/configuration/#reverse-proxy).
- **`TRUST_PROXY` must match the real number of proxy hops.** It now also decides which client a refresh token belongs to (IP address plus user agent), besides rate limiting and session IPs. Too low (or unset behind a proxy): every client has the proxy's address, so only the user agent tells them apart. Too high, or `true`: clients can spoof their address. `env.sample`, the Compose examples and the Helm chart set `1`; unset means no proxy is trusted (the docs used to say it defaulted to `1`).
- **Sessions: what users will notice.** Existing sessions carry over, and nobody is signed out by the upgrade itself. After it:
  - Logging out signs out every tab of that browser at once.
  - A password reset, ban or account deletion ends the user's open sessions immediately, with a message on the login page.
  - A refresh token re-presented after its 30-second grace window, or by a different IP address or user agent, ends the session. A user whose IP changes during a refresh (a phone switching from Wi-Fi to cellular, a browser mixing IPv4 and IPv6) can be signed out; this was already the case before. The backend logs `Refresh token reuse detected (by another client)` or `(after the grace window)` when it happens.
  - Tabs and desktop apps still running the 0.4.x client keep working; their live connection reconnects when their access token expires, until they reload or update.
- **Custom images:** an image built from a customised `backend/Dockerfile.prod` must also copy `backend/prisma.config.ts` into the runtime stage. Without it, `migrate deploy` (the entrypoint and the Helm migration job) fails with `The datasource.url property is required in your Prisma config file`. Also drop the Alpine stage's bcrypt rebuild (`npx @mapbox/node-pre-gyp install --build-from-source` and its `python3 make g++` build deps): bcrypt 6 ships prebuilt glibc and musl binaries, and the old step now fails with `bcrypt package.json is not node-pre-gyp ready`.
- **Database SSL:** `sslmode=require` (also `prefer` and `verify-ca`) in `DATABASE_URL` now verifies the server certificate, like `verify-full`. Before, it encrypted without checking the certificate. Instances that connect to a database with a self-signed or private-CA certificate must add `sslrootcert=/path/to/ca.pem` (with the CA certificate mounted into the container; the certificate must also match the hostname, or use `uselibpqcompat=true&sslmode=verify-ca&sslrootcert=...`) or, to keep the old unverified behaviour, use `sslmode=no-verify`. Otherwise the backend fails to connect at startup. `prisma migrate deploy` still uses its own driver, so the migration step can succeed while the app fails. Instances without SSL in `DATABASE_URL` (the Docker Compose and bundled Helm PostgreSQL defaults) are unaffected. See [Configuration](https://docs.semaphorechat.app/installation/configuration/).
- **Connection pool:** each backend process now opens at most 10 database connections (node-postgres' default; before it was Prisma's `2 × CPUs + 1`). The backend no longer reads the `connection_limit`, `pool_timeout`, `sslaccept` and `schema` URL parameters.
- **NestJS 12:** no configuration change. WebSocket messages now go through the same global validation, auth and timing as HTTP requests; clients see the same responses as before, and the per-message timing lines are logged at debug level.

## [0.4.3] - 2026-08-19

### Fixed

- **Windows Desktop App Crash on Launch** — Every Windows build of v0.4.0–v0.4.2 crashed at startup with `Invalid package config ...app.asar\electron\dist\package.json` (no window, orphaned background processes). The `build-electron` script wrote `electron/dist/package.json` with a shell `echo` under single quotes; on the Windows CI runner the script shell is cmd.exe, which treats single quotes as literal characters, so the shipped file was not valid JSON and Electron's module resolver threw before any app code ran. The file (and the `.cjs` renames) are now written by Node itself (`fs.writeFileSync`/`renameSync` + `JSON.stringify`), which is shell-independent, and `build:all` now fails the build if the emitted artifacts are missing or unparseable. **Note for Windows users on 0.4.0–0.4.2**: the app crashes before the auto-updater can run, so this one update must be installed manually — download and run the 0.4.3 installer (it closes the broken instances itself). Auto-update works again from then on. Windows users still on 0.3.x auto-update normally; Linux builds were never affected.

## [0.4.2] - 2026-08-18

### Changed

- **Inline GIF Embeds** — Messages consisting solely of a GIF URL (what the GIF picker sends) now render the animated GIF inline, Discord-style — no raw URL text, no generic link-preview card. Applies retroactively to existing GIF messages (including legacy Tenor ones); broken media URLs fall back to the old link rendering.

### Fixed

- **Linux .deb Auto-Update** — Desktop auto-update on .deb installs failed with `Command pkexec exited with code 127`: electron-updater 6.8.3 (current upstream included) wraps the install command in literal single quotes inside `bash -c`, so bash resolves the whole string as one nonexistent command name. Patched via `pnpm patch` to drop the bogus quoting on the pkexec/sudo path. **Note for existing .deb installs**: the updater that runs is the one already installed, so 0.4.x .deb users must install the next release manually once (`sudo dpkg -i <deb>`); auto-update works again from then on. AppImage users are unaffected.

## [0.4.1] - 2026-08-18

### Changed

- **GIF Search Provider: Giphy** — Switched the GIF search backend from Tenor to Giphy behind a new swappable provider interface; the API contract is unchanged. The picker now shows the required "Powered by GIPHY" attribution.

### Fixed

- **Replay Orphan Segment Sweep** — Replay egress segment directories no longer accumulate forever when their session row is gone (crashed recordings, missed egress webhooks, failed cleanup attempts, DB resets). An hourly reconciliation cron now deletes segment directories older than a grace period that no active session references. New env vars: `REPLAY_ORPHAN_SWEEP_ENABLED` (default `true`), `REPLAY_ORPHAN_SWEEP_GRACE_HOURS` (default `24`). Observed in production as ~5GB of orphaned recordings accumulating over 9 months.

### Upgrade notes

- `GIPHY_API_KEY` replaces `TENOR_API_KEY` (deprecated, ignored, startup warning). Instances using GIF search must swap the env var; nothing else changes.
- The replay orphan sweep is on by default and will delete any leftover orphaned segment directories (older than 24h, unreferenced by an active session) within an hour of upgrading — this is the intended cleanup of the accumulated leak. Set `REPLAY_ORPHAN_SWEEP_ENABLED=false` beforehand if you want to inspect those directories first.

## [0.4.0] - 2026-08-18

### Added

- **S3 Object Storage** — S3-compatible object storage backend for file uploads, selectable per-deployment alongside local filesystem storage (#427)
- **Password Reset via Email** — Self-service password reset flow over SMTP (#412)
- **Tenor GIF Picker** — GIF picker in the message composer, backed by a server-side Tenor search proxy (#411)
- **Incoming Channel Webhooks** — Create incoming webhooks per channel to post messages from external services (#413), with a per-webhook-id rate limit on the execute endpoint (#419)
- **Background Job Queue** — BullMQ-backed queue for async notification fan-out, with batched eligibility checks for large channels (#429)
- **Optimistic Message Sending** — Messages appear immediately with pending/failed states while the send round-trips (#431)
- **Cursor-Paginated Member Lists** — Community member lists use cursor pagination, with list caps applied consistently across the API (#430)
- **Push Mark-as-Read** — Action button on push notifications to mark the originating message read without opening the app (#438)
- **Electron Deep Links** — `semaphore://` custom protocol for deep-linking into the desktop app (#432)
- **Electron Hardening** — Explicit sandboxing, origin-checked permission requests, and secure-storage transparency for the desktop app (#420)
- **Electron PR Smoke Build** — CI now produces a smoke build of the desktop app on every PR (#421)
- **Accessibility: Mention/Emoji/Menus** — Keyboard navigation and ARIA support for the mention dropdown, emoji picker, and menus (#428)
- **Accessibility: Message List** — Keyboard navigation and screen-reader announcements for the message list (#434)
- **Error Boundaries** — App-level and route-level error boundaries so a component crash no longer blanks the whole page (#418)
- **Helm S3 Configuration** — New `fileStorage.s3.*` values to configure S3-compatible object storage from the chart, with the multi-replica-guard relaxed accordingly (#433)
- **Helm `backend.extraEnv`** — Inject arbitrary env vars into the backend container for optional features (Tenor, SMTP, job tuning)

### Changed

- **Message Dispatch Pipeline** — Consolidated message send/broadcast logic into a shared dispatch pipeline with Redis-backed WS throttle state (#422)
- **Single Virtualized Message List** — `virtua` is now the only message-list renderer, removing the legacy non-virtualized fallback (#426)
- **RBAC Permission Cache** — Redis-backed permission cache with epoch-based invalidation, cutting repeated permission-check DB load (#423)
- **Presence Re-render Fix** — Presence events no longer re-render whole member lists (#424)

### Fixed

- **WebSocket Payload Serialization** — WS payloads are normalized to JSON wire form at emit, so raw `Date` fields no longer arrive as `{}` on clients connected to a different replica (notepack encoding under the Redis adapter) (#441)
- **Unread Badges** — Stopped peer DM reads from wiping unread badges on other devices; auto-read now gates on window focus (#436)
- **Live-Edge Detachment** — Fixed cache corruption and stranding at the `MESSAGE_MAX_PAGES` cap, including virtua-prepend detection at the cap (#404) (#415, #416)
- **Thumbnail Backfill OOM** — Batched and deferred thumbnail backfill on startup to avoid OOM on large instances (#410)
- **Trivy Findings** — Cleared newly flagged HIGH/CRITICAL vulnerabilities in the backend Docker image (#437); overrode `deepmerge-ts` to ^8.0.0 for CVE-2026-40345 (published 0.4.0 images include this)
- **E2E Compose Isolation** — E2E stack now runs under a dedicated Docker Compose project name, preventing collisions with dev containers (#414)
- **Electron CI Publish** — Restored `--publish never` for Linux electron-builder CI builds (#435)
- **Helm Chart** — Merged duplicate `redis.master` keys in values.yaml (the second `master:` block was silently clobbering the first, so the bundled Redis deployed without persistence). Changed unsafe defaults: `backend.replicaCount` now defaults to `1` (was `2`) and `fileStorage.enabled` now defaults to `true` (was `false`), so a fresh install doesn't silently lose uploaded files. The uploads PVC `accessMode` is now auto-selected (new `fileStorage.accessMode`, default `""`): `ReadWriteOnce` at 1 potential backend replica (works on any storage class, including RWO-only default provisioners), `ReadWriteMany` once the backend can scale beyond 1 — previously the chart always hardcoded `ReadWriteMany`, which left the PVC `Pending` forever on RWO-only clusters at default settings. Added render-time guards that fail `helm template`/`helm install` if (a) the backend's *potential* replica count — `backend.replicaCount`, or HPA `maxReplicas` when autoscaling is enabled (not `minReplicas`, which could otherwise be bypassed by an HPA scaling up later) — is `> 1` while `fileStorage.enabled=false` (set `fileStorage.allowEphemeral=true` to opt out), or (b) `fileStorage.accessMode` is explicitly forced to `ReadWriteOnce` while potential replicas `> 1`. **Behavior change for existing installs upgrading without pinning these values explicitly — PVC `accessModes` are immutable, so releases that already created a `ReadWriteMany` uploads PVC should pin `fileStorage.accessMode: ReadWriteMany` explicitly (see NOTES.txt on upgrade).** (#417)

### Upgrade notes

No breaking API changes in this release. All new environment variables are optional, and the features they gate are off by default — the one exception is thumbnail backfill, which is on by default but deliberately throttled (batched, delayed on startup, and rate-limited) so it doesn't spike memory or CPU on upgrade.

**Database migrations** — three new migrations are included and run automatically via the Helm pre-upgrade migrate Job (or the backend entrypoint's migration step under Docker Compose): `add_password_reset_tokens`, `add_channel_webhooks`, `membership_community_page_index`.

**New optional environment variables** (full reference: https://docs.semaphorechat.app/installation/configuration/):

- *S3 file storage* — `STORAGE_TYPE=S3` opts in; `S3_BUCKET`, `S3_REGION`, `S3_ACCESS_KEY_ID`, `S3_SECRET_ACCESS_KEY` are required when enabled; `S3_ENDPOINT` (custom/self-hosted endpoints, e.g. MinIO) and `S3_FORCE_PATH_STYLE` are optional. Leave `STORAGE_TYPE` unset to keep local filesystem storage.
- *SMTP password reset* — `SMTP_HOST`, `SMTP_PORT`, `SMTP_SECURE`, `SMTP_USER`, `SMTP_PASS`, `SMTP_FROM`. The feature auto-disables unless `SMTP_HOST`, `SMTP_FROM`, and `PUBLIC_APP_URL` are all set. `PUBLIC_APP_URL` is also used to build absolute URLs for incoming-webhook execution endpoints, so set it even if you don't use SMTP.
- *GIF search* — `TENOR_API_KEY`. Without it, the GIF picker is hidden in the UI and the `/gifs` search endpoint returns 503.
- *Background jobs* — `JOB_WORKER_CONCURRENCY` (default `4`, max jobs processed in parallel per queue per process) and `CHANNEL_MESSAGE_MEMBER_THRESHOLD` (default `5000` — public channels in communities above this member count skip `CHANNEL_MESSAGE` notification fan-out entirely, logged as a warning, to protect the database).
- *Thumbnail backfill* — `THUMBNAIL_BACKFILL_ENABLED` (default `true`), `THUMBNAIL_BACKFILL_BATCH_SIZE`, `THUMBNAIL_BACKFILL_STARTUP_DELAY_MS`, `THUMBNAIL_BACKFILL_THROTTLE_MS`.

**Helm-specific notes** (full reference: https://docs.semaphorechat.app/installation/kubernetes/):

- New `fileStorage.s3.*` values (`enabled`, `bucket`, `region`, `endpoint`, `forcePathStyle`, plus secret-backed credentials) configure S3 object storage from the chart, as an alternative to the PVC-backed local storage path.
- New `backend.extraEnv` lets you inject the environment variables above that don't have first-class chart values yet (SMTP, Tenor, job tuning) without forking the chart.
- Carried over from the `#417` fix in this release and worth re-flagging on upgrade: `backend.replicaCount` now defaults to `1` (was `2`), `fileStorage.enabled` now defaults to `true` (was `false`), and the uploads PVC `accessMode` is now auto-selected instead of hardcoded to `ReadWriteMany`. Existing installs with a `ReadWriteMany` uploads PVC should pin `fileStorage.accessMode: ReadWriteMany` explicitly before upgrading, since PVC `accessModes` are immutable.

**Multi-replica note**: WebSocket state is now Redis-backed (message-dispatch pipeline, #422) and notification fan-out runs through BullMQ on the same Redis instance (#429). Redis is now load-bearing for messaging correctness — not just scaling — at more than one backend replica; size and monitor it accordingly.

## [0.1.2] - 2026-03-12

### Added

- **Jump to Message** — Navigate to any message via around endpoint (#328)
- **DM Read Receipts** — Watermark-based read receipt indicators in DMs (#329)

### Fixed

- **Health Endpoint** — Check Redis and DB connectivity (#324)
- **Pinned Messages** — Render attachment previews in pinned messages panel (#325)
- **DM Hover Actions** — Fix DM message hover actions & Prisma config migration (#326)
- **Message Readers** — Only fetch message readers on tooltip hover
- **Push Notifications** — Suppression, service worker click navigation & DM sound suppression (#327)
- **Push Deep Links** — Push notification deep links use HashRouter paths (#319)
- **Mobile Notifications** — Mobile notification click navigates to channel instead of no-op (#317)
- **Replay Cleanup** — Handle ENOENT race in replay segment cleanup crons (#295)
- **Disconnected Devices** — Show disconnected device indicator in audio/video settings (#331)

## [0.0.10] - 2026-03-03

### Added

- **PostgreSQL Migration** — Migrated from MongoDB to PostgreSQL with Prisma ORM (#267)
- **DM Unread Badges** — Unread count badges on sidebar and DM list (#266)
- **Notification Sounds** — Full notification sound palette using Eb major pentatonic scale, wired across the app (#262)
- **Voice Mute Overhaul** — Server mute enforcement and persistent local volume controls (#261)
- **Voice Activity Gate** — Gate audio transmission based on voice activity threshold (#260)
- **FK Constraints** — Added foreign key constraints to all previously unenforced entity references (#268)
- **Helm Migration Job** — Pre-install/pre-upgrade database migration Job for Helm deployments

### Changed

- **Frontend Code Review** — Fixes across 9 audit phases (#273)
- **Backend Code Review** — Security, authorization, and data integrity fixes (#274)
- **README Rewrite** — Rewrote README and updated Docker Compose install guide (#254)

### Fixed

- **Notification Reliability** — 7 bug fixes for notification system reliability (#264, #275)
- **Voice Presence** — Stop Socket.IO disconnects from removing voice presence (#270)
- **Voice Activity Lockout** — Prevent gate lockout by cloning analysis track (#271)
- **Replay Capture** — Resolve race conditions and buffer overflow errors (#259)
- **Replay Audio Codec** — Use AAC audio codec for HLS replay egress (#167)
- **WebSocket Auth** — Prevent reconnection loop (#258)
- **WebSocket Validation** — Add whitelist/transform to WS gateway ValidationPipe (#269)
- **Electron Fixes** — Quit on window close when "Close to Tray" is disabled (#206), open links in default browser, fix signed URL 401s (#257), fix DM read receipt bugs (#265)
- **Reaction Grouping** — Group reactions in HTTP response for add/remove endpoints
- **Scroll Sentinel** — Use explicit '1px' for scroll sentinel height in MUI sx prop
- **Prisma Schema** — Replace @@unique with @@index on Role/UserRoles and ReadReceipt to fix prisma db push crashes
- **VAPID Keys** — Handle empty string VAPID keys in auto-generation conditional

## [0.0.3] - 2025-02-11

### Added

- **Reset Default Roles** — Communities can now reset roles back to defaults (#65)
- **Typed API Pipeline** — Shared WebSocket types package and fully typed API client generation (#53)
- **Screen Share Diagnostics** — Diagnostic logging for audio capture failures in screen sharing (#50)
- **Electron Screen Share** — Graceful audio fallback for improved Electron screen sharing

### Changed

- **TanStack Query Migration** — Migrated frontend from RTK Query to TanStack Query v5 (#59)
- **Backend Code Review** — Comprehensive backend code quality improvements (#44, #51)
- **Frontend Beta Readiness** — Frontend polish and readiness fixes (#45)

### Fixed

- **OpenAPI Response Types** — Added remaining response types, eliminating 93+ unknown type generations (#57, #63)
- **Replay Trim UI** — Fixed trim UI bugs, Wayland screen sharing, and Redux messages migration (#64)
- **PIP Auto-Restore** — Fixed auto-restore of picture-in-picture from maximized state on navigation
- **Video Overlay UX** — Improved video overlay interactions and fixed replay message bug (#47)
- **Production Dockerfile** — Fixed workspace layout, dist output path, and start script for production builds

### DevOps

- **GHCR Push on Main** — Docker images now push to GHCR on every push to main

## [0.0.1] - 2025-01-01

### Added

- **Real-time Messaging**
  - WebSocket-based messaging with instant delivery
  - File attachments with drag-and-drop support
  - Message reactions and emoji support
  - @mentions for users and groups (alias groups)
  - Message editing and deletion

- **Voice & Video**
  - LiveKit-powered voice and video calls
  - Screen sharing with system audio capture
  - Replay buffer for screen recording clips
  - Persistent voice connections across navigation

- **Communities**
  - Community-based server organization
  - Text and voice channels
  - Private channels with membership control
  - Community roles and permissions

- **Direct Messages**
  - Private 1:1 and group messaging
  - File attachments in DMs
  - Read receipts and typing indicators

- **User System**
  - User profiles with avatars and banners
  - Online/offline presence tracking
  - Friend system
  - Push-to-talk support

- **Notifications**
  - @mention notifications
  - Do Not Disturb mode
  - Desktop notifications (Electron)
  - Notification settings per channel/DM

- **Admin Dashboard**
  - Instance statistics and monitoring
  - User management (roles, bans)
  - Community management
  - Storage quota management
  - Instance roles configuration

- **Security**
  - JWT-based authentication
  - Role-based access control (RBAC)
  - Private channel membership
  - Instance and community invites

- **Deployment**
  - Docker Compose for development
  - Docker images for production
  - Helm chart for Kubernetes
  - Electron desktop app (Windows, Linux)
  - Auto-update support for Electron

### Technical

- NestJS backend with modular architecture
- React 19 frontend with Material-UI
- Redux Toolkit with RTK Query for state management
- PostgreSQL with Prisma ORM
- Redis for caching and WebSocket scaling
- LiveKit for WebRTC media
