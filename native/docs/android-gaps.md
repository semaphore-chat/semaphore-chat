# Android gap list

What the native Android app (`native/android`) still needs to be a finished, polished client.
The reference is everything a user can do on the web (`frontend/src`, mainly the phone-first
Lounge shell in `frontend/src/shell/lounge`) and on desktop native (`native/crates/semaphore-ui`,
`semaphore-app`), with `docs/parity-plan.md`'s inventory as the row list. The product rule
(Mike, 2026-12): every user-facing web/desktop feature is in scope on Android unless it truly
can't apply on a phone, and where the two differ, do what Discord's mobile app does. The UI bar
(Mike, 2026-11-30): Discord-dense, no dead space, consistent rounding, plain labels.

Read against the code on `main` at `30631b6bc` (2026-12-13). Slow mode, quotes, pins, webhook
posts, idle presence and the counts were corrected on 2026-12-24.

States: **done**; **partial** (what's missing is said); **missing**; **in flight** (a PR or
worktree is building it now); **n/a** (doesn't apply on a phone, with the reason).

Pointers are relative to `native/android/`, with `app/`, `screens/` and `kit/` short for each
module's `src/main/java/app/semaphorechat/android/` (so `screens/AuthScreens.kt` is
`screens/src/main/java/app/semaphorechat/android/screens/AuthScreens.kt`). FFI paths are under
`native/crates/semaphore-ffi/src/`.

**The FFI is mostly there.** Of the ~300 functions `semaphore-ffi` exports, Android calls about
100. The rest (community settings, roles, moderation, instance admin, friends, search, replay,
soundboard, diagnostics, read state) are exported and unused: most gaps below are Kotlin and
Compose work. The few that need Rust first are marked **FFI** in the table and listed under
"Rust work first".

## 1. Feature table

### Auth and onboarding

| Area | Feature | Status | Pointer | Issue |
|---|---|---|---|---|
| Auth | Server address entry and probe | done | `screens/AuthScreens.kt:123` | |
| Auth | Password sign-in | done: a failure is named in core's words (wrong password, too many tries, no connection, banned) | `screens/AuthScreens.kt:205` | |
| Auth | Session restore; unreachable and expired handling | done: while the app is on screen an unreachable start tries again after 2 s, then longer waits up to 60 s, and at once when the network or the app is back; sign-in says why a session ended | `screens/AuthScreens.kt:273`, `app/AppModel.kt` (`restore`) | |
| Auth | Sign out (with confirm) | done | `screens/SettingsScreens.kt:284` | |
| Auth | Registration (server mode, invite code) | done: in the app, with the server's mode, core's field rules and the server's refusal; an opened invite link fills the code (#1202), and sign-in and Create an account say "You have an invite waiting" (the public lookup names no community) | `screens/AuthScreens.kt` (`RegisterScreen`), `app/AuthStore.kt` | #1170 |
| Auth | Forgot / reset password | done: in the app: send the mail, then paste the link or token, or open `semaphore://reset-password`; another server's link never sends its token (#1202) | `screens/AuthScreens.kt` (`ForgotPasswordScreen`, `ResetPasswordScreen`), `app/AuthStore.kt` | #1170 |
| Auth | Sign in with the browser (PKCE) | done: a Custom Tab opens the server's page; it hands the code back in an `app.semaphorechat.android://sign-in` link to `BrowserSignInActivity`, not a loopback listener, which a frozen background app can't answer; shown only where the server says `appBrowserLogin` | `screens/AuthScreens.kt` (`BrowserSignInPanel`), `app/AuthStore.kt`, `app/BrowserSignInActivity.kt` | #1170 |
| Auth | Warning when another device signs in or a sign-in provider is connected | done: a banner with Review sessions and Dismiss, on whatever screen is up, per account | `app/AccountNoticeStore.kt`, `screens/TopChrome.kt` | |
| Auth | Warning when the phone can't keep you signed in | done: once per run after sign-in, and on the sign-in screen when the saved session couldn't be read | `app/AccountNoticeStore.kt`, `screens/TopChrome.kt` | |
| Auth | First-run instance setup | n/a: finished on the web, as on desktop (owner decision) | `screens/AuthScreens.kt:181` | |
| Auth | Join a community by invite link or code | done: "Add a community" sheet (dock "+", sheet foot, empty state); core reads the link and refuses another server's | `screens/CommunityAddSheet.kt`, `app/CommunityAddStore.kt` | |
| Auth | Create a community | done: same sheet, core's field rules, shown only with the permission | `screens/CommunityAddSheet.kt`, `app/CommunityAddStore.kt` | |

### Communities and channels

| Area | Feature | Status | Pointer | Issue |
|---|---|---|---|---|
| Communities | Community dock with unread and mention marks | done | `screens/LoungeScreens.kt:353` | |
| Communities | All communities sheet with find | done (its foot has "Add a community"; it lacks the web's Notifications and Your profile rows: #1157) | `screens/LoungeScreens.kt:402` | |
| Communities | Community icons and avatars as pictures | done: avatars and community icons load through core's file cache | `kit/kit/Avatar.kt:106` (#1197) | |
| Communities | Channel list with unread and mention marks | done | `screens/LoungeScreens.kt:305` | |
| Communities | Voice room cards with who's in and who's talking | done: everyone is listed by name with muted, moderator-muted and deafened marks (muted only in the room you are in); a press opens their profile, on someone live their share (long press: profile) | `screens/LoungeScreens.kt:331` | |
| Communities | Private channels (shown to members, lock icon) | done | `screens/ChatScreen.kt:649` | |
| Communities | Composer gates: read-only, slowmode, timeout | done: in slow mode the words stay, Send is off and core's line counts down (read-only and timeout replace the field) | `app/Composer.kt`, `screens/ComposerArea.kt`, `native/crates/semaphore-core/src/commands/slowmode.rs` | |
| Communities | Live structural updates (channels, roles, kicks) | done (core events; app re-reads) | `app/CoreStore.kt` | |
| Communities | Member list: online/offline, hoisted roles, role colours | done: the members sheet, with a group per role shown separately (core's, by role id), Online and Offline, names in role colours (core's `role_colour` for the theme; offline ones stay dim), "N online" and "Showing N online members" when the online list is cut. Names on messages, reply quotes, search results and pins are coloured too (not in DMs, on webhooks or on rows that mention you), and a profile's role pills carry the dot | `screens/MembersSheet.kt:50`, `app/CoreStore.kt:909` (#1194) | |
| Communities | Member profile sheet (from a member, a name or a mention); your own profile | done (top role only; friends and Block in its action slot, #1174; moderation goes there too: #1190) | `screens/ProfileSheet.kt`, `PeopleHosts.kt` | #1157 |
| Communities | Channel header menu; per-channel notification level; Mark as read | done (the channel sheet, from the header's title and Channel options and a long press on a channel row; Search messages (#1171) and Pinned messages (#1161)) | `screens/ChannelMenu.kt`, `app/ChannelMenuStore.kt` | #1172 |
| Communities | Community menu; Invite people | done: Invite people (reuses my newest good 7-day, 10-use link, else makes one; other options offer "Create new link"; Copy, Share) and Community settings, by the user's rights there, above Leave community; Mark all as read and Notification settings (the account's notification page, as on desktop) for every member (#1261) | `screens/CommunitySettingsScreens.kt`, `app/CommunityAdminStore.kt` | #1186 |
| Communities | A #channel mention inside a DM does nothing when tapped | done: looked up across the loaded communities, opened over its home | `app/AppModel.kt` (`openMentionedChannel`) | #999 |

### Messaging

| Area | Feature | Status | Pointer | Issue |
|---|---|---|---|---|
| Messaging | Message list: older/newer pages, day separators, grouping, Jump to latest | done | `screens/ChatFormat.kt:111`, `app/ConversationStore.kt:572` | |
| Messaging | Send with nonce, optimistic row, retry/discard a failed send | done | `app/Composer.kt:570`, `app/ConversationStore.kt:636` | |
| Messaging | Markdown display (bold, italic, strike, code, code blocks, links) | done | `kit/kit/chat/MessageText.kt:166` | |
| Messaging | Drafts per conversation | done (in memory) | `app/AppModel.kt:526` | |
| Messaging | Mentions: @user, @here/@everyone, groups, #channel autocomplete | done: in DMs and groups their people, in a private channel those who see it; a row says who @here reaches and how many a group holds (core's words). A thread in a DM suggests nobody | `app/Composer.kt` | |
| Messaging | Replies: quote, jump to the original, reply from a message | done: a tap on a quote goes to the original, loading it when needed; a jump tints its message for 3 s | `screens/ChatScreen.kt`, `app/ConversationStore.kt` | |
| Messaging | Pending reply shows its quote | done: the reply banner shows the parent's author and first line, and the pending row carries the quote at once | `app/Composer.kt:751`, `screens/ComposerArea.kt` (#1169) | #1163 |
| Messaging | Threads: screen, replies, composer, follow | done | `screens/ThreadScreen.kt:83`, `app/ConversationStore.kt:525` | |
| Messaging | Reactions: toggle, add any, who reacted | done | `app/ConversationStore.kt:675`, `screens/MessageActionSheets.kt:208` | |
| Messaging | Emoji picker (unicode and custom, search) | done | `kit/kit/chat/EmojiPicker.kt:222` | |
| Messaging | Recently used emoji (picker section, quick reactions) | done | `app/RecentEmoji.kt`, `kit/kit/chat/EmojiPicker.kt` | #1164 |
| Messaging | GIF embeds | done | `kit/kit/chat/RemotePictures.kt:210` | |
| Messaging | GIF picker (the emoji panel's GIFs tab) | done | `kit/kit/chat/GifPicker.kt`, `app/GifStore.kt` | #1060 |
| Messaging | Edit message | done: words the server refuses are never lost: the edit reopens, or if you are writing something else a bar offers Edit again | `app/Composer.kt`, `screens/ComposerArea.kt` | |
| Messaging | Delete message | done (a moderator's removal asks for a reason, #1190, and moderators see who removed a message and why) | `app/ConversationStore.kt` | |
| Messaging | Actions sheet: quick reactions, reply, thread, edit, copy, delete, pin | done (also Select text, which opens the words in a sheet to copy a part) | `screens/MessageActionSheets.kt:57` | |
| Messaging | Copy message link; this server's links open in the app | done: Copy message link (a thread's messages link to the thread, at its first message, the web's form) and a channel's Copy link; this server's channel, DM and message links open in the app at the message (same scheme, host and port); other links open in a Custom Tab | `app/LinkOpener.kt`, `app/AppModel.kt` (`openAppLink`), `screens/MessageActionSheets.kt`, `screens/ChannelMenu.kt`, core `deep_links.rs` | #1177 |
| Messaging | Pin / unpin | done: a pinned message has a pin mark | `app/ConversationStore.kt`, `kit/kit/chat/MessageRow.kt` | |
| Messaging | Pinned messages list | done: a sheet from the channel sheet's "Pinned messages (n)", newest pin first, a small picture or video still before the words, Unpin for those who may, live as pins change; a pin jumps to its message or thread through `AppModel.openMessage` | `screens/PinsSheet.kt`, `app/PinsStore.kt`, `app/PinsHost.kt` | #1161 |
| Messaging | Message search | done (a screen from the channel sheet's "Search messages" and the DM details sheet's "Search messages" (Info), as Discord mobile: "This channel" / "All channels", results a page at a time, kept per conversation for the session; a result jumps through `AppModel.openMessage`) | `screens/SearchScreen.kt`, `app/SearchStore.kt`, `app/SearchHost.kt` | #1171 |
| Messaging | Attachments: send photos/videos and files, progress, retry, remove | done: pictures show small in the tray and while they go up, with the percent | `screens/ChatScreen.kt:419`, `screens/MessageAttachments.kt`, `kit/kit/chat/FilePictures.kt` | |
| Messaging | Attachments: take a photo or video; share into the app from other apps | done: the attach sheet's Take a photo and Record a video (the camera app through the FileProvider, after the camera permission the app's call camera already declares); a share's text and files land in the chosen conversation's composer, unsent, through a "Share to" picker (recent, DMs, channels, search) | `screens/ChatScreen.kt` (`AttachSheet`), `screens/ShareSheet.kt`, `app/CameraCapture.kt`, `app/ShareHost.kt` | #1178 |
| Messaging | Paste a picture, or send one from the keyboard | done: a picture pasted from the clipboard or sent by the keyboard (its GIFs and stickers) joins the tray as a picked file does, several at once; other files are refused in words, words in the same paste go into the field, and an edit takes no pictures and says so | `kit/kit/chat/Composer.kt`, `app/Composer.kt` | |
| Messaging | Server's `max_file_bytes` in the composer | done: the picker and share use the server's `maxFileBytes`, capped by Android's own limit | `app/Attachments.kt:61`, `screens/ChatModels.kt:320` (#1198) | #1160 |
| Messaging | Images inline, file cards | done: files and sounds have a Save button, also in the message's actions (the system's save dialog) | `kit/kit/chat/Attachment.kt`, `screens/MessageAttachments.kt` | |
| Messaging | In-app image and video viewer, video playback | done: zoom, swipe, swipe to close, Share, Save, videos play in it; deep zoom is soft (tiled decoding: #1232) | `kit/kit/chat/MediaViewer.kt`, `app/MediaViewerHost.kt` | #1159 |
| Messaging | Inline audio player | done: the row plays in place (play/pause, position and length, a seek bar, speed from 0.5x to 2x as on videos, loading and failure); one sound at a time, transient media focus so another app or a call pauses it, and it stops when the conversation closes or a call is joined | `kit/kit/chat/AudioRow.kt`, `app/AudioPlayer.kt`, `screens/ChatScreen.kt` | #1176 |
| Messaging | Link previews | done | `app/ConversationStore.kt:198`, `kit/kit/chat/RemotePictures.kt:132` | |
| Messaging | Custom emoji in message text | done (reply quotes are core's plain text: `:name:`) | `kit/kit/chat/MessageText.kt` | #1175 |
| Messaging | Webhook messages | done: tagged APP, and the name opens no profile | `app/ConversationStore.kt`, `kit/kit/chat/MessageRow.kt` | |
| Messaging | Typing: send and show | done | `app/Composer.kt:423`, `screens/ChatScreen.kt:354` | |
| Messaging | Typing stops after 5 s idle | done: "stopped typing" goes 5 s after the last keystroke | `app/Composer.kt:497` (#1206) | #1162 |
| Messaging | Mark read | done | `app/ConversationStore.kt:622` | |
| Messaging | Unread divider and jump to first unread | done | `screens/ChatScreen.kt` (ChatList), `app/ConversationStore.kt` (`readUnread`, `markAllRead`) | #1173 |
| Messaging | DM "Seen by" | done: under my newest sent message in a DM or group, live; a group's line opens everyone in a sheet (DMs only, as the web) | `app/ConversationStore.kt` (`readSeen`), `kit/kit/chat/ChatBits.kt` (`SeenLine`), `screens/MessageActionSheets.kt` (`SeenBySheet`) | #1173 |
| Messaging | TalkBack announcement of new messages | done: a polite live region says "Author: preview" for one message arriving while the reader is scrolled up, or "N new messages" for a burst in the 2 s window, as the web and desktop do | `screens/MessageAnnouncer.kt`, `screens/ChatScreen.kt` | #1193 |
| Messaging | Message length limit and counter | done: the server's `maxMessageLength` counter by Send in its last tenth, Send off over it | `app/Composer.kt:958`, `screens/ComposerArea.kt` (#1230) | #1167 |
| Messaging | Composer formatting keys (Ctrl+B/I) | n/a: no keyboard shortcuts on a phone, as Discord mobile | — | |

### DMs, groups and friends

| Area | Feature | Status | Pointer | Issue |
|---|---|---|---|---|
| DMs | DM and group list in the inbox | done; the conversation whose call you are in is marked | `screens/InboxScreen.kt:185` | |
| DMs | DM conversation | done | `screens/ChatScreen.kt:268` | |
| DMs | New DM / group (people picker) | done; a new group can be named, and its details list who is online and offline | `screens/PeopleSheets.kt:84`, `app/PeopleStore.kt:52` | |
| DMs | Group details: members, add people, leave | done | `screens/PeopleSheets.kt:224` | |
| DMs | DM unread counts (dock badge) | done | `screens/LoungeScreens.kt:353` | |
| DMs | Friends: list, requests, add, remove | done (the inbox's Friends entry with a requests badge; Online / All / Pending / Blocked; Add friend by username; Remove on the profile. A request from another person raises one silent alert, with Accept and Decline, that opens Friends > Pending and goes when the request ends; a switch turns it off: #1251) | `screens/FriendsScreen.kt`, `app/FriendsStore.kt`, `app/FriendsHosts.kt` | #1174 |
| DMs | Block / unblock | done (Block on the profile, behind a confirm; Unblock there and on the Blocked tab) | `screens/FriendsScreen.kt` (`ProfileFriendButtons`), `app/FriendsHosts.kt` | #1174 |

### Voice, video, screen shares, replay

| Area | Feature | Status | Pointer | Issue |
|---|---|---|---|---|
| Voice | Pre-join sheet, join, leave | done: who is in the room updates while the sheet is open, with deafened and moderator-muted marks (someone's own mute is not known before joining) | `screens/PrejoinSheet.kt`, `app/VoiceStore.kt` | |
| Voice | Mute, deafen | done: the mic, deafen and camera buttons are core's, as desktop's (names, states and reasons): a moderator's mute, a timeout with its end, a channel that only listens, a failed microphone, rejoining and a failed camera (Retry) are each said, on the button and on the line under the row; a disabled button says why on a press | `screens/CallControlsRow.kt`, `app/CallAdapter.kt` | |
| Voice | Speaking indicators | done | `kit/kit/voice/SpeakingAvatar.kt:37` | |
| Voice | Video tiles, screen-share tile | done: a tap on a share or a camera (your own included) shows it large with the whole picture, the others in a strip under it (beside it in a much wider than tall space); a tap on the large one goes back, a tap in the strip swaps, a long press opens the person's options (a tap still does on a tile with only an avatar); a share is never cropped, in the grid, large or fullscreen; Call options > Only show people sharing (remembered on the phone) leaves out the tiles with only an avatar, unless nobody has a camera or share | `kit/kit/voice/ParticipantGrid.kt`, `kit/kit/voice/FocusedStream.kt`, `screens/VoiceScreens.kt` | |
| Voice | Immersive landscape view of a share | done: the focused share's Fullscreen button shows it alone in landscape with the bars hidden, an overlay of controls that hides itself, and Back or the share ending back to the large view | `screens/FullscreenShare.kt`, `app/FullscreenWindow.kt` | #994 |
| Voice | Watch / Stop watching (opt-in streams) | done: a camera or share downloads nothing until Watch (tile button, tap on a share, or the options sheet); Stop watching in the sheet, the large view and fullscreen; core's `track_reception` decides, and a watched picture off screen is paused, not dropped | `app/voice/SubscriptionPolicy.kt`, `app/voice/CallWatches.kt`, `kit/kit/voice/ParticipantGrid.kt` | #1125 |
| Voice | Finding shares | done: Live marks on tiles and on the current room's card, "Live: Sam" in the call's status line and call bar, moving between shares under the large one; who is live in a room you are not in is missing (the server does not send it) | `kit/voice/ParticipantGrid.kt`, `screens/VoiceScreens.kt`, `screens/LoungeScreens.kt` | |
| Voice | Persistent call bar elsewhere in the app | done: it and the other app-wide rows sit above the page, not over its header | `kit/kit/voice/CallBar.kt:52` | |
| Voice | Rejoin and recovery after network loss | done | `app/voice/Rejoin.kt` | |
| Voice | Connection quality indicator | done: your bars always in the call's header (and on the call bar when poor); a tile's only when poor or lost | `kit/kit/voice/QualityBars.kt`, `screens/VoiceScreens.kt` | #1183 |
| Voice | Audio output choice (speaker, earpiece, Bluetooth) | done | `kit/kit/voice/AudioOutputSheet.kt:29` | |
| Voice | Mic test and level meter; camera test | done: Settings > Voice & video, before a call: Test mic moves the call's meter (its own processor, so the same scale and gate) and Test camera shows a preview, with Flip on a phone with two cameras. Nothing is recorded or sent; both are released on Stop, on leaving the page or the app and when a call rings or starts, and are refused during one | `app/DeviceTest.kt`, `app/DeviceTestHost.kt`, `screens/SettingsScreens.kt` | |
| Voice | Voice processing, mic quality, voice-activity threshold | done | `app/voice/MicProcessor.kt:28`, `screens/SettingsScreens.kt:443` | |
| Voice | Push to talk (hold-to-talk button); camera flip | done: Settings > Voice & video > Input mode (voice activity or push to talk, stored on the phone); with push to talk the talk button (call page, fullscreen share and call bar) opens the mic only while held (the hold lasts until that finger lifts, wherever it slid to, with a short vibration on open and close unless a screen reader explores by touch), a muted mic stays muted, and the ring follows the gate; with the camera on, the call bar's flip switches the phone's camera for the call (a rejoin and a camera off/on keep it) | `app/voice/MicProcessor.kt`, `app/voice/LiveKitMediaEngine.kt`, `screens/VoiceScreens.kt`, `screens/SettingsScreens.kt` | #1057 |
| Voice | Per-user volume, mute for me, stream volume | done (a tap or long press of a tile; kept on the phone per signed-in account; a share with sound has a speaker button on the large and fullscreen view, and someone at 0% wears a "muted for you" mark on their tile) | `screens/ParticipantSheet.kt`, `app/ParticipantVolumes.kt` | #1181 |
| Voice | Server mute shown and enforced | done | `screens/VoiceModels.kt:80` | |
| Voice | Moderator server mute / remove from call | done (`remove_from_call`; the call's community's kick, timeout and ban follow it, see Moderation) | `screens/ParticipantSheet.kt`, `app/VoiceStore.kt` | #1181 |
| Voice | DM calls, incoming call ring and screen | done | `app/VoiceStore.kt:107`, `app/IncomingCallActivity.kt:31` | |
| Voice | DM calls through Telecom (Bluetooth, car) | done, off unless turned on until it has been tried on real phones: the call system registers, rings, outgoing, audio routes and hold are in. A cellular call puts a DM call on hold: the call bar and the call screen say "On hold" and offer Resume where Mute is. Settings > Voice & video > DM calls has the switch "Use the phone's call system", shown when Telecom registered; `TelecomSwitch.DEFAULT` is false, and one last change flips it | `app/telecom/`, `app/IncomingCallNotification.kt`, `app/SettingsHost.kt`, `screens/SettingsScreens.kt`, `screens/VoiceScreens.kt`, `kit/voice/CallBar.kt` | #1008 |
| Voice | Soundboard playback | done: the call header's Soundboard button (READ_SOUNDBOARD_SOUND, channel calls) opens the sounds. Where the server has sound events, each phone plays the file itself, muted mic or not, into the call's playout, or on a track of its own when nothing else is playing (tried on the emulator, not on a phone); with an old server or an old client in the call, a press is mixed into the mic as before. Settings > Voice & video > Soundboard volume (0 is off). Deafen, server mute and cooldown turn the board off; a playing sound can be stopped | `screens/CallSoundboard.kt`, `app/voice/EventSounds.kt`, `app/voice/SoundboardMixer.kt`, `app/CallSoundboardStore.kt` | #1182, #1309 |
| Voice | Who played a sound, "Mute soundboard" per person | done: a chip on their tile while the sound plays (emoji and name, the emoji alone on a narrow tile), and "Mute soundboard" in someone else's sheet in a channel call | `kit/voice/ParticipantGrid.kt`, `screens/ParticipantSheet.kt`, `app/ParticipantVolumes.kt` | #1309 |
| Voice | Entrance sound | done: "Entrance sound" in the community menu and at the foot of the call's soundboard (a sheet: pick or None, Play on this phone only at media and soundboard volume, not during a call, cut after 6 s); Settings > Voice & video > Play entrance sounds, for every server | `screens/EntranceSoundSheet.kt`, `app/EntranceSoundStore.kt` | |
| Voice | Join/leave and mute cues | done: core's cues in the call's audio (voice-communication usage, no focus); nothing after the call (no disconnected or call-ended sound); undeafen, camera on and off and a moderator's mute too; Settings > Voice & video > Call sounds has a switch and a play button for each and a volume (a preview out of a call is silent on silent, vibrate and Do Not Disturb); no "deafened" cue anywhere yet | `app/CallCues.kt` | #1183 |
| Voice | Camera publish | done | `app/CallService.kt:73` | |
| Voice | Screen share publish | n/a: the phone only watches shares | — | |
| Voice | Replay capture, trim, share; clip library | missing (FFI replay calls unused but `retry_replay`) | — | #1184 |
| Voice | Voice diagnostics sheet, join-failure report | done: Call options › Call details (engine stats through `MediaEngineHost.diagnostics`, Copy report); classified failed-join alert with Retry and Details; core sends the join-failure report. Call options also opens Settings > Voice & video | `screens/CallDetails.kt`, `app/voice/StatsSummary.kt` | #1185 |
| Voice | Why a call ended, and why a join failed | done: core's words for every ending (joined from another device, removed, channel closed, access lost, declined, connection lost) and failed join, the same as desktop; Retry only where it can help; a room closed because everyone lost the server is rejoined | `screens/CallNotices.kt`, `app/CallNoticeAdapter.kt`, `app/voice/LiveKitRoomGateway.kt` | #907 |
| Voice | Call in a floating window (picture-in-picture) | done (tried on the emulator, not on a phone): leaving the app from the call page while a picture shows shrinks the call into Android's own window: the large picture, else a watched share, else a camera; Mute (or Resume), Turn off camera and Leave; closing it keeps the call; a ring or friend request while it is up is a notification. Android 12+ enters by itself, 8 to 11 from the home gesture. Turned off in the app's page of Android's settings | `app/CallWindow.kt`, `app/InWindow.kt`, `screens/CallWindowModels.kt`, `kit/voice/CallWindowTile.kt` | |
| Voice | Keep awake during a call | done: the call keeps running with the screen off; the screen itself stays on while the call page shows a picture | `app/KeepAwake.kt`, `screens/KeepScreenOn.kt` | |
| Voice | Call notification with mute / camera | done (Android only) | `app/CallNotification.kt:101` | |

### Presence

| Area | Feature | Status | Pointer | Issue |
|---|---|---|---|---|
| Presence | Online/offline, live | done: members and DMs show who is online, kept live from core's presence | `screens/MembersSheet.kt:111`, `app/CoreStore.kt:909` (#1194) | |
| Presence | Idle/away | done: the phone reports idle, and members and DMs show who is idle | `app/HostLifecycle.kt`, `screens/MembersSheet.kt` | #1070 |
| Presence | Status dot on avatars | done | `kit/kit/Avatar.kt:95` | |

### Notifications

| Area | Feature | Status | Pointer | Issue |
|---|---|---|---|---|
| Notifications | Mentions list, open, mark read, mark all read | done | `screens/InboxScreen.kt:214`, `app/InboxStore.kt:193` | |
| Notifications | Older notifications; dismiss one | done: Mentions and All read older pages as the list nears its end (a spinner row; a failed page shows the server's words with Try again); a mention's long press or its options button opens a sheet with Mark as read (while unread) and Dismiss, which takes it off once the server agrees (no undo, as on web and desktop; the system notification stays, since a dismiss is not a read) | `screens/InboxScreen.kt` (`MentionOptionsSheet`), `app/InboxStore.kt` (`loadMore`, `dismiss`) | #1180 |
| Notifications | System notifications for DMs, mentions and channels; tap opens | done | `app/Notifications.kt:224`, `app/MainActivity.kt:762` | |
| Notifications | Reply and Mark as read actions; conversation style | done: Reply (inline text) and Mark as read on messaging-style notifications | `app/NotificationActions.kt`, `app/Notifications.kt:382` (#1210) | #1179 |
| Notifications | Push (UnifiedPush) and the connection service | done; a chat read on another device takes its pushed notification down, also while the app is closed, and messages sent after the one read stay (#1367). "Notifications on this phone" is the phone's own switch (on until turned off here, back on after a sign-out; the account's Desktop notifications no longer apply to the phone): off drops its push and background connection, works offline, and a call rings only while the app is on screen | `app/Push.kt:721`, `app/ConnectionService.kt:35` | |
| Notifications | Push setup and troubleshooting | done (Android only) | `screens/PushHelpScreens.kt:119`, `:216` | |
| Notifications | Notification settings: quiet hours, defaults; sounds | done; sounds are chosen in Android's own notification settings, which a row opens (the in-app choice did nothing here) | `screens/SettingsScreens.kt:301` | |
| Notifications | Bundled notification sounds | done: bundled DM, mention and channel sounds, quiet by ringer mode, in the v2 channels | `app/MessageChannels.kt:51` (#1210) | #1158 |
| Notifications | A tap during sign-in can be lost | done: kept while the session is signed in but not yet marked | `app/AppModel.kt` (`openLink`) | #1052 |
| Notifications | Auto-mark read on view | done (core) | `app/ConversationStore.kt:622` | |
| Notifications | Launcher badge | n/a: Android draws it from the notifications | — | |

### Profile and settings

| Area | Feature | Status | Pointer | Issue |
|---|---|---|---|---|
| Settings | Edit profile: name, status, about, avatar, banner | done; the card in the settings list shows your status and opens your profile | `screens/SettingsScreens.kt:807` | |
| Settings | Profile of another user | done (the profile sheet) | `screens/ProfileSheet.kt` | #1157 |
| Settings | Notifications, Voice & video, Appearance, Privacy, Sessions, Updates | done | `screens/SettingsModels.kt:20` | |
| Settings | Self-update from the signed feed | done (Android only): the row can be closed per version and is hidden during a call | `app/UpdateController.kt:42` | |
| Settings | About: version, licence, source, third-party licences | done: Settings > About (the version, AGPL-3.0-only, Source code in the browser, the bundled libraries with their licences) and the version at the foot of Settings | `screens/SettingsScreens.kt` (`AboutScreen`), `app/SettingsHost.kt` | #1193 |
| Settings | Keyboard shortcuts sheet | n/a (phone) | — | |
| Settings | Desktop app tab (close to tray, backend URL) | n/a (desktop only) | — | |

### Community settings, roles, moderation, invites

| Area | Feature | Status | Pointer | Issue |
|---|---|---|---|---|
| Community admin | Overview: name, description, avatar, banner, delete | done: the draft with the unsaved-changes bar (as Profile), icon and banner pickers with upload progress, fields disabled without UPDATE_COMMUNITY, Delete community with the name typed (the kit ConfirmDialog's `phrase`) | `screens/CommunitySettingsScreens.kt`, `app/CommunityOverviewStore.kt` | #1186 |
| Community admin | Invites: create, copy, delete; custom link | done: the settings shell (a section per right, closed when the right goes) and Invites (every invite of the community's the user may see, status, uses, expiry, creator; Delete where the server allows it). Above them, the community's custom link: how many joined with it, Copy and Share, and with UPDATE_COMMUNITY and CREATE_INVITE, set, change and turn off | `screens/CommunitySettingsScreens.kt`, `screens/CustomLinkCard.kt`, `app/CommunitySettingsHost.kt`, `app/CustomLinkStore.kt` | #1186 |
| Community admin | Channels: create, edit, delete, reorder | done: Settings > Channels (text channels and voice rooms in order; a row's sheet moves it up or down one place with its position shown, opens Edit channel, and deletes after a question, never `general`), Create channel (type, name, private) from there, the home's "+" on Channels and the community menu, and Edit channel (name, slowmode, private with the channel's MANAGE_CHANNEL_PERMISSIONS, delete) with the unsaved-changes bar. There is no topic: no layer has one | `screens/ChannelSettingsScreens.kt`, `app/CommunityChannelsStore.kt` | #1187 |
| Community admin | Private channel membership | done: Settings > Private channels (with CREATE_MEMBER or DELETE_MEMBER, each showing its own action) lists the private channels; a channel's Members lists who is in it, removes after a question, and adds from the community's members not in it yet, searched by name or username. Edit channel links to it for a private channel | `screens/ChannelAccessScreens.kt`, `app/ChannelAccessStores.kt` | #1187 |
| Community admin | Webhooks | done: a text channel's Webhooks (from its row's sheet in Settings > Channels or Edit channel; MANAGE_WEBHOOKS alone opens Settings > Channels for it): the list, Delete after a question, Create webhook (name, optional avatar URL) and the new URL shown once, held in memory only; Copy URL marks the clip sensitive on Android 13+, and Back or Done before copying asks "You haven't copied the webhook URL. Close anyway?" | `screens/ChannelAccessScreens.kt`, `app/ChannelAccessStores.kt` | #1187 |
| Community admin | Roles: editor, reorder, reset | done: Settings > Roles (highest first, Member last; a row's sheet moves it up or down one place with its position shown, opens Edit role or View role, and deletes after a question), Create role, the editor (name, locked on a default role; a switch per permission in the web's groups, the ones the user doesn't hold off; unknown ones kept under Other) with the unsaved-changes bar, Reset default roles behind a question. Every lock and reason is core's (`RoleRow` flags; the owner skips rank). Name colour (nine presets, hex or none, previewed on dark and light) and "Show members separately in the member list", not for Member or on an older server; a save refused because someone else changed them keeps your edits, shows what is saved and offers theirs. The list marks coloured roles with their dot | `screens/RoleSettingsScreens.kt`, `app/CommunityRolesStore.kt` | #1188 |
| Community admin | Role assignment | done: a member's Manage roles (from the Manage roles row on their profile and on the members sheet's long press; your own too) with a box per role, each tap saved on its own as on Discord mobile; a role's Members (from its row's sheet and its editor) lists who holds it with Remove, searches, and adds from the community's members. Each give or take spins until the server answers and core's lists show it; a refusal shows the server's words. Every lock and reason is core's (`MemberRolesView`, `RoleRow.assignable`); a holder who outranks the user is refused by the server, on that row | `screens/RoleAssignScreens.kt`, `app/RoleAssignStore.kt`, `app/RoleAssignHosts.kt` | #1188 |
| Community admin | Channel permission overrides | done (#1306): a channel's Permissions (from its row's sheet in Settings > Channels or Edit channel, with the channel's MANAGE_CHANNEL_PERMISSIONS), as the desktop's: the Private switch (moved from Edit channel), the roles that can see a private channel, the presets, and an Advanced permissions page (deny, inherit or allow each action for @everyone or one role). Core's `AccessDraft` holds every rule (locks, who sees it, kept allows, hiding it from yourself); privacy and permissions save together with the unsaved-changes bar, and after another admin's save both changes are kept (current servers). An older server gets no View control and says so. The draft survives rotation and the move between the two pages, not process death (no settings draft does). The members sheet of a restricted channel lists only who can see it (#1349) | `screens/ChannelPermissionsScreens.kt`, `app/ChannelPermissionsStore.kt` | #1188, #1306 |
| Community admin | Members tab | done: Settings > Members (with CREATE_MEMBER, UPDATE_MEMBER, or KICK, TIMEOUT or BAN): the members with their top role and when they joined, a name or username filter, a row opening the member's actions (Manage roles, kick, timeout, ban as core allows, and their profile; your own row with UPDATE_MEMBER, for Manage roles), and Add members (a username search with Add) | `screens/MembersSettingsScreens.kt`, `app/MembersAdminStores.kt`, `app/MembersSettingsHost.kt` | #1189 |
| Community admin | Mention groups | done: Settings > Mention groups lists "@name" with its member count; a group's editor (or New mention group) has the name (the server's rule), the members picked from the community with a search and Select all, Save or Create group, and Delete group behind a question; each part by its own right | `screens/MembersSettingsScreens.kt`, `screens/MentionGroupsModels.kt`, `app/MembersAdminStores.kt` | #1189 |
| Community admin | Custom emoji management | done: Settings > Custom emoji (MANAGE_EMOJIS): the emoji with their picture, shortcode and who added them, Delete after a question; Upload emoji opens the photo picker, checks the file as the server does (PNG, GIF or WebP, 256KB) and opens a sheet with the picture and a shortcode from the file's name, then uploads with progress; a refusal stays in the sheet in the server's words | `screens/CommunityAssetsScreens.kt`, `app/CommunityAssetsStores.kt` | #1189 |
| Community admin | Soundboard management | done: Settings > Soundboard (CREATE or DELETE_SOUNDBOARD_SOUND): the sounds with their emoji, Play (fetched and played on this phone only, at media volume, only on a tap, one at a time, stopped by leaving the page, the background or another app's audio; not during a call) and Delete; Add sound opens the file picker, takes Android's names for M4A, MP3 and Opus as the server's types, checks size, type and the 30-second length on the phone, and opens a sheet with a Play for the clip, its name from the file's and an optional emoji | `screens/CommunityAssetsScreens.kt`, `app/CommunityAssetsStores.kt`, `app/SoundPreview.kt` | #1189 |
| Moderation | Kick, ban, timeout from a member | done: a Moderation group on the member's profile, a long press on their row in the members sheet, and someone's sheet in a channel call (the call's community, with Manage roles; none in a DM call); Kick, Timeout (presets) or Remove timeout, Ban (permanent or a preset length), each with an optional reason; an action their rank stops shows disabled with why | `screens/ModerationSheets.kt`, `app/ModerationStore.kt`, `app/ModerationHosts.kt` | #1190 |
| Moderation | Ban list, timeout list, moderation log | done: Settings > Moderation, with Bans (VIEW_BAN_LIST), Timeouts (VIEW_BAN_LIST or TIMEOUT_USER) and Log (VIEW_MODERATION_LOGS) as tabs; Unban or Remove on a row the user may lift, with a reason; the log's filter and Load more; a timeout's end re-reads the list | `screens/ModerationSettingsScreen.kt`, `app/ModerationSettingsStore.kt` | #1190 |
| Moderation | Reason when removing someone else's message | done: the delete question asks for one when it is a moderator's removal | `screens/MessageActionSheets.kt` | #1190 |
| Moderation | Permission-gated actions | done: message actions by `MessageRights` and member moderation by core's `ModerationTargetView`, each action hidden or off with why | `screens/MessageActions.kt:48`, `screens/ModerationModels.kt:71` (#1277, #1293) | #1186–#1190 |

### Instance admin

| Area | Feature | Status | Pointer | Issue |
|---|---|---|---|---|
| Instance admin | Dashboard and attention items | done: Settings > Instance admin's Dashboard, shown only with READ_INSTANCE_STATS: the attention items core ranks (an action opens the page it names; a page this build hasn't got, or the user may not open, says why), the six totals (tiles open Users, Communities and Invites; Banned opens Users filtered to banned people), and the server's and storage's figures. Every page and action is core's (`InstanceAdminCaps`, `AdminDashboardView`) | `screens/InstanceAdminScreens.kt` (`InstanceDashboardScreen`), `app/InstanceAdminStore.kt`, `app/InstanceAdminHost.kt` | #1191 |
| Instance admin | Users (incl. password reset) | done: Settings > Instance admin > Users (READ_USER): a name/username/email search (300 ms), All/Active/Banned and All/Owner/User filters, a page at a time with Load more, and a user's page with ban/unban, reset password, delete, set/remove owner, instance roles and the storage quota (MANAGE_USER_STORAGE). Each action is off with core's reason (`AdminUserActions`); ban, delete and owner ask first, Reset Password checks 8–128 with show, Generate and Copy, Joined and Last seen show under the name, the quota is whole GB, roles are given and taken one at a time and a failure stays on its row | `screens/InstanceAdminScreens.kt` (`InstanceUsersScreen`, `InstanceUserScreen`), `app/InstanceAdminStore.kt` | #1191 |
| Instance admin | Communities | done: Settings > Instance admin > Communities (READ_ALL_COMMUNITIES): a search (300 ms), one dense row per community with its member and channel counts, a page at a time with Load more, and a community's page with its counts and messages. Delete community (DELETE_COMMUNITY) asks for the community's name typed and sends nothing if it changed or the right went; a refusal stays in the confirm | `screens/InstanceAdminScreens.kt` (`InstanceCommunitiesScreen`, `InstanceCommunityScreen`), `app/InstanceAdminStore.kt` | #1191 |
| Instance admin | Instance invites | done: Settings > Instance admin > Instance invites (READ_INSTANCE_INVITE): the list with its status, uses, expiry, creator and auto-join communities; Copy link marks the row Copied; Delete asks first and a refusal stays in the question; Create Invite (CREATE_INSTANCE_INVITE) picks max uses, expiry and the communities new users join, or none (Default alone when it exists, else all), and the new link is copied | `screens/InstanceAdminScreens.kt` (`InstanceInvitesScreen`), `app/InstanceAdminStore.kt` | #1191 |
| Instance admin | Instance roles | done: Settings > Instance admin > Roles (READ_INSTANCE_SETTINGS): one row per instance role with its first permissions and Default/Custom, opening the role's page. New role and Save (UPDATE_INSTANCE_SETTINGS) group the permissions as core's `instance_action_groups()` does, only `grantable` ones on and unknown ones kept; Save sends the whole draft and a refusal stays in the editor. The page's Actions group has Members (the role's users in a dialog) and Delete role, which asks first (never the default role, and off with why when the role is not deletable) and removes it from everyone | `screens/InstanceAdminScreens.kt` (`InstanceRolesScreen`, `InstanceRoleEditorScreen`), `app/InstanceAdminStore.kt` | #1191 |
| Instance admin | Storage and quotas | done: Settings > Instance admin > Storage (MANAGE_USER_STORAGE): the Everyone / Over 75% / Over 90% filter, one row per user with used of quota and percentage, opening a sheet with Set quota and Recalculate, a page at a time with Load more; the quota dialog takes whole GB (0 for none, a refusal stays in it) and Recalculate has its own spinner and failure. The dashboard's over-quota item opens the page on Over 90% | `screens/InstanceAdminScreens.kt` (`InstanceStorageScreen`), `app/InstanceAdminStore.kt` | #1191 |
| Instance admin | Instance settings | done: Settings > Instance admin > Instance settings (READ_INSTANCE_SETTINGS): name, description, registration mode (with its hint), default quota in whole GB and max file size in MB, validated as the server does; Save (UPDATE_INSTANCE_SETTINGS) sends only what changed and waits on core's op, a refusal stays on the form | `screens/InstanceAdminScreens.kt` (`InstanceSettingsScreen`), `app/InstanceAdminStore.kt` | #1191 |
| Instance admin | Debug page | n/a: not built on desktop either (owner decision) | — | |

### Platform

| Area | Feature | Status | Pointer | Issue |
|---|---|---|---|---|
| Platform | Refresh token in the Android keystore | done | `app/KeystoreSecretStore.kt:50` | |
| Platform | Network loss, suspend and resume | done | `app/HostLifecycle.kt:16`, `app/AppHost.kt` (`watchNetwork`) | |
| Platform | "You're offline" and "Reconnecting" outside chats | done: a line above every signed-in screen; chats and threads keep their own | `app/TopChromeHost.kt`, `screens/TopChrome.kt` | |
| Platform | Copy to clipboard | done | `app/MainActivity.kt:910` | |
| Platform | `semaphore://` links open the app | done: community, channel, DM list, DM, invite and reset-password (signed out); after sign-in when signed out; a place this account can't see says so; a link never joins, sends or calls | `app/src/main/AndroidManifest.xml`, `app/SemaphoreHost.kt` (`openAppLink`), `app/AppModel.kt` | #1177 |
| Platform | Invite links open the join flow | done: `semaphore://join/CODE` opens the invite's check (after sign-in when signed out; Create an account gets the code); https links can't be App Links on self-hosted servers, so they are pasted | `app/src/main/AndroidManifest.xml`, `app/AppModel.kt` (`openInviteLink`) | |
| Platform | Share target (receive from other apps) | done: `SEND`/`SEND_MULTIPLE` for text, images, video, audio and `application/*` (no `*/*`); `ShareActivity` checks the share (no `file:`, none of the app's own providers, at most 10 files) and hands it to `MainActivity` with the grant; files copied into the cache at once (the server's limit a file, 1 GB in all, free-space margin, 30 s stall), as picked files are, and uploads stream from the copy (#1222), held through a sign-in, dropped at sign-out; direct-share shortcuts for recent conversations | `app/ShareActivity.kt`, `app/ShareIntake.kt`, `app/ShareCopier.kt`, `app/ShareStore.kt`, `res/xml/shortcuts.xml` | #1178 |
| Platform | Finish an upload after leaving the app | done: core stays connected while something sent is unfinished, push mode included; files upload under a `dataSync` foreground service with progress and Cancel, and a file that can't be sent leaves a notification; missing: an upload lost with a killed process isn't cleared up or said (#1622) | `app/UploadService.kt`, `app/UploadWatch.kt`, `app/UploadNotification.kt` | #1622 |
| Platform | Tablet, foldable and landscape layouts | done: the list beside the chat, and the section list beside the open page in settings, community settings and the instance admin; rotating or folding without the activity restarting (a change of screen density still restarts it) (`MainActivity` configChanges; `DeviceUnfoldTest` on an emulator checks the same activity, typed text and focus; open menus, the draft and a zoomed picture are checked in unit tests). From 1200 dp the members (or a DM's details), the pins and the search are a third pane beside the chat, moving to and from their sheets (and the search page) with their text, results and scroll place; whether the members show is kept on the device | `screens/Panes.kt`, `app/LoungeHost.kt`, `app/SidePanelHost.kt`, `app/SettingsPagesHost.kt` | #1192, #1378 |
| Platform | Single instance, tray, app menu, window state | n/a (desktop only) | — | |

### Counts

Rows are the features above; a row with an issue that is a bug counts as partial.

| Area | Done | Partial | Missing | In flight | n/a |
|---|---|---|---|---|---|
| Auth and onboarding | 11 | 0 | 0 | 0 | 1 |
| Communities and channels | 13 | 0 | 0 | 0 | 0 |
| Messaging | 37 | 0 | 0 | 0 | 1 |
| DMs, groups, friends | 7 | 0 | 0 | 0 | 0 |
| Voice, video, replay | 28 | 0 | 1 | 0 | 1 |
| Presence | 3 | 0 | 0 | 0 | 0 |
| Notifications | 10 | 0 | 0 | 0 | 1 |
| Profile and settings | 5 | 0 | 0 | 0 | 2 |
| Community settings, moderation | 16 | 0 | 0 | 0 | 0 |
| Instance admin | 7 | 0 | 0 | 0 | 1 |
| Platform | 9 | 0 | 0 | 0 | 1 |
| **Total** | **146** | **0** | **1** | **0** | **8** |

## 2. Polish problems found in the code

All are in #1193 unless another issue is named.

- **"On the web" dead ends.** (Creating and joining communities: done, #1165; registering and
  resetting a password: done, #1202.) `screens/AuthScreens.kt:181` (finish setup on the web) stays
  by decision.
- **UI text outside the shared text objects.** Done: the inline literals named here now live in
  their `*Text` objects (`AuthText`, `StartText`, `LoungeText`, `VoiceCallText`, `SettingsText`,
  `AboutText`, the kit's `KitText` and the chat/voice components' objects).
- **TODO / FIXME:** none in `native/android/*/src/main`.
- **Error states with no way on.** Done: the All communities sheet's failure has Try again (the
  store's retry); "Semaphore Chat didn't start" has Try again (it starts the core again) and Use
  another server (it starts the core and opens the server picker).
- **Loading/empty/error states.** The screens have them (Lounge, inbox, chat, thread, settings
  sections, people picker). The reaction people sheet has an empty line but no loading or error
  state (`screens/MessageActionSheets.kt:208-215`); it reads core's cache, so this is minor.
- **Off-system toast.** "Message copied" is still a platform `Toast` (`copyToClipboard` in `app/MainActivity.kt`):
  the kit has no notice or snackbar component, so it stays until one exists.
- **Settings rows that do nothing:** none found; every row in `SettingsSection` opens a screen.
- **Back handling.** Back pops the app's stack (`app/MainActivity.kt`), overlays take it first
  (kit `Dialog.kt:62`, `Overlays.kt:56`), the composer's reply/edit mode and emoji panel close on
  Back (`screens/ChatScreen.kt:490-491`), unsaved settings flag instead of leaving
  (`screens/SettingsScreens.kt:104`), and a focused share returns to the grid
  (`screens/VoiceScreens.kt:94`). Predictive back is enabled
  (`android:enableOnBackInvokedCallback="true"` on the application, targetSdk 35 at
  `app/build.gradle.kts:22`), and every handler is Compose's `BackHandler` (no `onBackPressed`
  override), so the preview works. A jump to a mention or a notification tap during sign-in no
  longer loses its target (#1052, fixed with #1177).
- **Version and licences.** Done: the version is at the foot of Settings and on Settings > About,
  with the licence, the source link and the third-party licences.

## 3. Rust work first

- **`reset_password`** (**done**, #1202): core has it
  (`semaphore-core/src/commands/onboarding.rs:197`), `semaphore-ffi/src/onboarding.rs:410`
  exports it, and the app's Forgot password uses it.
- **Search paging** (**done**, #1171): `semaphore-ffi/src/reading.rs` exports core's cached, paged
  `search_results` / `load_more_search`, as desktop reads them.
- **Browser sign-in redirect** (**done**, #1170): desktop's PKCE flow redirects to a loopback
  listener, which Android can't count on (a backgrounded app is frozen while the Custom Tab is in
  front, and the user isn't brought back). Core's app-link attempt (`start_app_browser_sign_in`,
  `finish_browser_sign_in`) has the web page hand the code to the app's package in an `intent:` URL
  (`return=android`; servers say `appBrowserLogin`).
- **Idle on the wire** (**done**, #1070): the server sends who is idle, core keeps it and takes the
  phone's own state (`set_idle`).

Everything else on this list has its FFI calls already.

## 4. Build order

Work units sized for one PR each, in order of user value. "Files" names the hot files each unit
must touch; two units sharing a hot file can't run at the same time without a rebase. Every UI
unit adds or updates stories (`screens/src/test/.../stories`) and runs
`native/scripts/android-ui-review.sh`.

**Hot files.** `app/MainActivity.kt` (routes and every screen's wiring), `screens/Navigator.kt`
(routes), `app/AppModel.kt`, `app/CoreStore.kt`, `screens/ChatScreen.kt` (chat, header,
composer), `screens/LoungeScreens.kt` (community home, dock, sheet), `app/VoiceStore.kt` and
`screens/VoiceScreens.kt` (calls), `app/src/main/AndroidManifest.xml`. Almost every unit adds a
route or a host in `MainActivity.kt`; keep those edits small (one `when` branch and one host
call each) so rebases stay trivial, and land units one after another rather than truly in
parallel where they share a file below.

Avatar pictures (#1197), the member list (#1194), the pending reply quote (#1169) and
`max_file_bytes` (#1198) have landed.

### Wave 1: everyday chat (highest value)

| # | Unit | Issues | Files | Depends / parallel |
|---|---|---|---|---|
| 1 | Profile sheet from a member, name or mention; own profile | #1157 | new `ProfileSheet.kt`, `PeopleHosts.kt`, `ChatScreen.kt` (author tap) | after members lands. Units 11, 19, 25 and 30 need it |
| 2 | Create and join a community; invite links | #1165 | `LoungeScreens.kt`, manifest, `Navigator.kt` | done |
| 3 | In-app image and video viewer | #1159 | new viewer screen, `FileOpener.kt`, `ChatScreen.kt` (tile tap) | parallel with 2; the only `ChatScreen` change is the tap |
| 4 | Channel header menu: notification level, Mark as read (**done**: `ChannelMenuSheet`; pass `onSearch` / `onPins` in `ChannelMenuHost`) | #1172 | `ChatScreen.kt` header, `LoungeScreens.kt` (row long-press) | after 2 (`LoungeScreens`). Units 5 and 6 plug into its menu |
| 5 | Pins list (**done**: `PinsSheet`, `PinsStore`; jumps through `AppModel.openMessage`, which search reuses) | #1161 | new sheet, header menu | after 4 |
| 6 | Message search (**done**: FFI paging, `SearchScreen`, `SearchStore`) | #1171 | **FFI paging first**, new screen, header menu | after 4; Rust part can start at once |
| 7 | Unread divider, jump to first unread, DM Seen by | #1173 | `ChatScreen.kt` list, `ConversationStore.kt` | after 3; not with 5/6 in the same week (list vs header: usually rebases cleanly) |
| 8 | Notification sounds; Reply / Mark as read actions | #1158, #1179 | `Notifications.kt`, `Push.kt`, res/raw | parallel with everything in `screens/` |
| 9 | GIF picker; recent emoji; custom emoji in text | #1060, #1164, #1175 | composer area of `ChatScreen.kt`, kit `EmojiPicker.kt`, kit `MessageText.kt` | after 7, or split: #1175 (kit only) can run in parallel |
| 10 | Typing idle; message length limit | #1162, #1167 | `app/Composer.kt` (+ backend/web for #1167) | parallel with screen units |

### Wave 2: people and links

| # | Unit | Issues | Files | Depends / parallel |
|---|---|---|---|---|
| 11 | Friends and blocking | #1174 | new Friends screen, `InboxScreen.kt` entry, `Navigator.kt` | done |
| 12 | Links into the app; Copy message link | #1177, #999 | manifest, `LinkOpener.kt`, `AppModel.kt`, `MessageActions.kt` | done (with #1052) |
| 13 | Share target; take a photo | #1178 | manifest, new picker sheet, attach sheet | done |
| 14 | Mentions: load older, dismiss | #1180 | `InboxStore.kt`, `InboxScreen.kt` | after 11 (`InboxScreen`) |
| 15 | Audio player | #1176 | kit `Attachment.kt`, `ChatScreen.kt` attachments | after 3 |
| 16 | Register, reset password, browser sign-in | #1170 | `AuthScreens.kt`, `AuthStore.kt`, `AppModel.kt`, manifest | done: register and reset (#1202); browser sign-in in an app link |

### Wave 3: calls

All call units touch `VoiceScreens.kt` and `VoiceStore.kt`: run them one after another.

| # | Unit | Issues | Depends |
|---|---|---|---|
| 17 | Hold-to-talk, camera flip | #1057 | — |
| 18 | Watch / Stop watching | #1125 | — |
| 19 | Participant sheet: volumes, mute for me, moderator mute/remove | #1181 | after 1 (profile from the sheet) |
| 20 | Cues and connection quality | #1183 | — |
| 21 | Soundboard | #1182 | — |
| 22 | Immersive landscape view of a share | #994 | — |
| 23 | Telecom for DM calls | #1008 | `IncomingCall*.kt`, `CallService.kt`; parallel with 17–22 |
| 24 | Diagnostics sheet | #1185 | — |
| 25 | Replay capture and clip library | #1184 | after 3 (player) and 1 (clips on the profile) |

### Wave 4: running a community

A settings shell first, then one section per PR. Sections are separate files once the shell
exists, so 27–30 can run in parallel with each other (each adds one section and one entry to the
shell's list).

| # | Unit | Issues | Depends |
|---|---|---|---|
| 26 | Community menu, Invite people, settings shell, Overview, Invites | #1186 | after 4 (menu) and 2; done |
| 27 | Channels, private channels, webhooks | #1187 | after 26 |
| 28 | Roles, assignment, channel overrides | #1188 | after 26 |
| 29 | Members, mention groups, emoji, sounds | #1189 | after 26 |
| 30 | Moderation | #1190 | after 26 and 1 (actions on the profile) |

### Wave 5: the rest

| # | Unit | Issues | Depends |
|---|---|---|---|
| 31 | Polish sweep (inline text, About, error states, toast, predictive back, TalkBack) | #1193 | after waves 1–2 settle; split per item if needed |
| 32 | Idle presence (**done**) | #1070 | backend and core first |
| 33 | Tablet and foldable layouts | #1192 | after the wave 1 screens exist; touches the frame of every screen, so run alone |
| 34 | Instance administration | #1191 | after 26 (reuses the settings shell's patterns) |

Bugs and CI flakes already filed (#1040, #1044, #1052, #1053, #1062, #1063, #875) are outside
these units; #1052 belongs with unit 12 (links and taps open the right place).
