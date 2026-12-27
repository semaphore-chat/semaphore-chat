# What the website says the app can do

One line per statement about the app: where the site says it, and what proves it. A change to the
app that makes a line untrue changes the site in the same PR; a new statement on the site gets a
line here.

The evidence comes from the preview's notes and from a search of this repository. "Check" means
the file named is where to look, not that the sentence was tested in the running app.

Status: **ok** = in 0.18.0 by those notes; **main** = on main, not released; **open** = must be
confirmed or made true before the site goes public.

## Open before launch

| Statement | Page | Proof or what is missing | Status |
|---|---|---|---|
| Replay: the desktop app keeps the last ten minutes on your own computer (not the server), up to twenty if you set it | welcome, replay clips, overview | `native/crates/semaphore-app/src/local_replays.rs`, `local_replay_minutes` in semaphore-core (#1781, #1799, #1803, #1810); not on by default yet | open |
| Replay sound: system audio, your microphone, other people's voices, any mix; everyone is told and can keep their voice out | replay clips | `backend/src/appearance-settings/`, #1795, #1804, #1809; the desktop records voices and its capture dialog has the three switches (`native/crates/semaphore-app/src/root/replay/local/sounds.rs`), both only with `SEMAPHORE_LOCAL_REPLAYS=1` | open |
| The trim dialog on the site matches the app's | welcome, replay clips | Compared state by state with `native/crates/semaphore-ui/src/replay/` and its `replay-trim*` stories (#1836): words, order, keys, both bars, Start/End here, zoom, limits, pickers, what follows Capture. The app has the sound switches only with `SEMAPHORE_LOCAL_REPLAYS=1` (the row above) | ok |
| Doesn't: "Capture from a browser or the Android app" | replay clips | The server's recorder (`recorder/`, `backend/src/livekit/livekit-replay.service.ts`) can still capture from a browser; true only once it is gone | open |
| The "In the app" trimming picture (`trim-*.webp`, also the overview card) is a render of the app's trimmer, with the three sound switches | replay clips, overview, welcome without script | `src/pics/trim-dark.webp`, `trim-light.webp`, rendered from the dialog with sound choices (`CaptureReplayDialog::set_sound`); the app offers them only with `SEMAPHORE_LOCAL_REPLAYS=1` (see the replay sound row) | open |
| "Upload anything until you capture. The recording ... is deleted when you stop sharing, or when you close a capture you had open" | replay clips | Ending a share stops the recorder, which deletes every file no snapshot holds (`Recorder::stop` in `native/crates/semaphore-replay/src/recorder.rs`); an open capture dialog holds them until it closes (`Watch`, `Files` in `native/crates/semaphore-app/src/local_replays.rs`). Quitting closes it (`LocalReplays::close`); what a killed app left is deleted at the next start (`sweep_left`). A clip already being sent stays in the clips folder until it is sent or discarded. Read in the code, not run | ok |
| "Semaphore has nowhere to upload an ID" | why-leave | The account has username, password, email (optional) and invite code (`backend/src/user/dto/create-user.dto.ts`, `RegisterForm.tsx`); the profile has display name, avatar, banner, bio and status (`update-profile.dto.ts`); `User` in `schema.prisma` has no age, birth date or document field; uploads are only the kinds in `ResourceType` (pictures, attachments, emoji, clips, sounds). Sign-up and profile screens looked at in Ladle | ok |
| "Semaphore started because sharing your screen in good quality on Discord takes a subscription" | why-leave | Confirmed by the owner, 2026-12-26. The sentences after it are the owner's opinion | ok |
| "A company that has to grow every quarter ..." (marked as opinion) | why-leave | Opinion | open |
| Every dated line about Discord, and its limits and prices | why-leave, welcome | Sources linked on the page (`src/data/timeline.ts`); all opened and compared on 2026-12-26 except the three help center pages, which refuse automated reading: open those by hand before launch, and the prices again | open |
| Sign-up never asks for an age | why-leave (implied) | Same proof as the row above: no such field in the form, the request or the table. A sign-in provider the server's owner sets up asks what it likes on its own pages; Semaphore asks it for the name and email (`openid email profile` by default) | ok |

## Screen sharing and voice

| Statement | Page | Proof | Status |
|---|---|---|---|
| Up to 4K 60 with the game's sound from the desktop app; 1080p60 from a browser | welcome, overview, voice and screens | `native/crates/semaphore-ui/src/voice/picker.rs`; `docs-site/docs/architecture/voice-video-quality.md` | ok |
| Upload figures per resolution and frame rate (about 9 Mbps at 1080p60 per viewer) | voice and screens, install | Formula of `screen_share_bitrate` in `src/components/Quality.astro`; `native/crates/semaphore-media-livekit/src/video/publish.rs` | ok |
| Rooms you click to join; stay connected while you read; several shared screens at once; grid, sidebar or one big picture | overview, voice and screens | `native/crates/semaphore-ui/src/voice/stage.rs` | ok |
| Cameras, push to talk or voice activity, noise suppression, echo cancellation, a volume per person and per stream | voice and screens | `native/crates/semaphore-ui/src/voice/`, `frontend/src/features/voice/voiceActions.ts` | ok |
| Voice at 48, 96 or 128 kbps | voice and screens | `frontend/src/utils/voiceQuality.ts` | ok |
| A voice channel can set its own bitrate; about 256 kbps of voice is the most that is sent, whatever is set | voice and screens | `backend/src/channels/dto/update-channel.dto.ts`, `native/crates/semaphore-core/src/voice_bitrate.rs` (#1815, #1833) | main |
| Soundboard: everyone in the room hears it; no slot limit | voice and screens, welcome | `native/crates/semaphore-ui/src/voice/soundboard.rs`, `backend/src/soundboard/` | ok |
| You can pick a sound that plays when you join a voice room | voice and screens | `backend/src/soundboard/entrance-sound.service.ts`, `frontend/src/shell/lounge/pieces/community/EntranceSoundDialog.tsx`, `native/crates/semaphore-ui/src/shell/lounge/entrance_sound.rs` | main |
| Post a clip to a channel or a direct message, keep it in your library, choose which show on your profile, download | welcome, replay clips | `backend/src/livekit/clip-upload.service.ts`, #1764 | ok (from the desktop's own recording: main) |

## Chat, messages and rules

| Statement | Page | Proof | Status |
|---|---|---|---|
| 4,000 characters per message | chat, welcome | `shared/src/messageLimits.ts` | ok |
| Replies, threads, reactions, pins, mentions (person, group, everyone), search, bold, code blocks, link previews | chat, welcome | `backend/src/messages/`, `backend/src/notifications/` | ok |
| GIF search once the server has a Giphy key | chat | `backend/src/gifs/`, `backend/env.sample` | ok |
| Custom emoji with no slot limit | chat, welcome | `backend/src/custom-emoji/` | ok |
| Files up to 1 GB by default, changeable per server | chat, welcome | `backend/src/common/constants/storage-limits.constant.ts`, migration `20261225000000_default_max_file_size_1gb` | ok |
| Slow mode | chat | `backend/src/channels/` | ok |
| Webhooks | chat | `backend/src/webhooks/` | ok |
| A community can have its own invite link with a readable name | your rules | `backend/src/invite/custom-link.service.ts` (#1818, #1830, #1814) | main |
| One server holds several communities; "What Discord calls a server is a community here" | welcome, your rules, overview | `model Community` in `backend/prisma/schema.prisma`, `POST /community` in `backend/src/community/community.controller.ts`; `docs-site/docs/installation/first-run.md` | ok |
| Your list only has the communities you are in (also the made-up raid night, book club and flat, and what each person's dock holds) | welcome, your rules | `GET /community/mine` (`community.controller.ts`), `findAll(userId)` reads memberships (`community.service.ts`); the dock is built from that list (`frontend/src/shell/lounge/pieces/ShellDock.tsx`) | ok |
| "can the book club see #loot-drama" / "no. they don’t even know it’s there" (chat lines) | welcome | A non-member gets no list entry and no read access (`@RequiredActions(READ_COMMUNITY)` on `GET /community/:id`, `rbac.guard.ts`). Not true of the server's owner. A joke between members, not a promise: creating a community with a taken name fails ("Duplicate community name") | ok |
| Each community has its own roles | your rules | `Role.communityId`, `UserRoles.communityId` in `schema.prisma` | ok |
| A moderator in one community is one only there; bans, timeouts and the log belong to one community | your rules, welcome | `UserRoles.communityId`, `CommunityBan`, `CommunityTimeout`, `ModerationLog.communityId` in `schema.prisma`; `banUser` in `backend/src/moderation/moderation.service.ts` removes only that membership. Roles for the whole server exist too (`Instance Admin`) | ok |
| An invite says which communities it lets you into | your rules | `communityIds` in `backend/src/invite/dto/create-invite.dto.ts`; joined at sign-up in `backend/src/user/user.service.ts` (`defaultCommunityIds`) | ok |
| Friends and direct messages work across communities | your rules | No community check in `backend/src/friends/friends.service.ts` or `createDmGroup` in `backend/src/direct-messages/direct-messages.service.ts` | ok |
| Search finds people you share a community with, or anyone by exact username | your rules | `searchUsers` in `backend/src/user/user.service.ts`; the owner and holders of the instance `READ_USER` right find everyone | ok |
| Whoever owns the server can see every community | your rules | `InstanceRole.OWNER` skips RBAC (`backend/src/auth/rbac.guard.ts`); no default role has `READ_ALL_COMMUNITIES`, so admins are not claimed to | ok |
| Sign-in through your own identity provider (OpenID Connect) | your rules | `docs-site/docs/installation/sign-in-provider.md`, `CHANGELOG.md` 0.18.0 (#1721) | ok |
| Sign in on your phone by scanning the QR code a signed-in computer shows (Settings, Sessions); the server's owner can turn it off | on your phone, get the app | `native/crates/semaphore-ui/src/settings/show_code.rs`, `native/android/screens/src/main/java/app/semaphorechat/android/screens/CodeSignInScreen.kt`, `backend/src/auth/device-link.controller.ts` (#1801 to #1832) | main |
| Direct messages and groups of up to 20, group calls, one inbox | direct messages | `backend/src/direct-messages/direct-messages.constants.ts` | ok |
| "Seen by", friends and who is online, per-channel notifications, Do Not Disturb with hours | direct messages | `frontend/src/kit/chat/SeenLine.tsx`, `backend/src/notifications/dnd.util.ts`, `backend/src/friends/` | ok |
| Roles with rights per role and channel, private channels, timeouts, kicks, bans, moderation log, expiring invites, storage limits | your rules, welcome | `backend/src/roles/`, `backend/src/moderation/`, `backend/src/invite/` | ok |
| Whoever runs the server can read text messages; not end-to-end encrypted | your rules | `docs-site/docs/privacy.md` | ok |
| 33 themes or your own colors, one for dark and one for light, changed only for you | make it yours, welcome | `design/themes.json`, `native/crates/semaphore-ui/src/settings/appearance.rs` | ok |

## Apps and running a server

| Statement | Page | Proof | Status |
|---|---|---|---|
| Android app with calls, push to talk, camera flip, notifications with reply; iPhone, iPad and Mac use the web app | on your phone, welcome | `native/android/` (`NotificationActions.kt`) | ok |
| Calls keep running when you leave the app; desktop app sits in the tray | on your phone | `native/android/`, `native/crates/semaphore-app/src/desktop.rs` | ok |
| Windows, Android and AppImage update themselves; .deb and .rpm fetch the update and you run one command | on your phone, get the app | `native/crates/semaphore-update/`, `native/docs/packaging.md` | ok |
| Download sizes, system requirements, version 0.18.0 | get the app, welcome | The 0.18.0 release; update at every release (`src/pages/get-the-app.astro`, `src/data/downloads.ts`) | ok |
| Windows warns because the app isn't code-signed; Smart App Control blocks it | get the app, install | `docs-site/docs/installation/desktop-app.md`; remove once signed | ok |
| The desktop app can be signed in to several servers at once; the Android app to one | get the app | `native/crates/semaphore-app/src/root/manage.rs`, `services.rs` | main |
| Docker 20 and Compose 2; two DNS records; ports 443, 80, 7881, 7882; the commands; setup token; backup and update | install | `docs-site/docs/installation/docker-compose.md`, `backend/src/onboarding/` | ok |
| A Helm chart for Kubernetes | install, llms.txt | `helm/`, `docs-site/docs/installation/kubernetes.md` | ok |
| Free software under the AGPL-3.0 | every page | `LICENSE.md` | ok |
| Servers don't connect to each other or to Discord; no import | why-leave | Nothing in the code does either | ok |
