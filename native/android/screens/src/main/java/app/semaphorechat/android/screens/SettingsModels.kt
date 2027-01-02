// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.ThemeOption
import app.semaphorechat.android.kit.voice.VideoSurface
import androidx.compose.ui.graphics.ImageBitmap

/**
 * What the settings screens draw, as plain Kotlin (the web's `screens/settings/`): the app's
 * stores build these from core's views, and the stories build them by hand. The words, limits and
 * validation are the web's.
 */

/**
 * The sections, in the web's order (`sections.ts`). Sign out is a row under the list, not a
 * section.
 */
enum class SettingsSection(val title: String) {
    Profile("Profile"),
    Notifications("Notifications"),
    Voice("Voice & video"),
    Appearance("Appearance"),
    Privacy("Privacy"),
    Sessions("Sessions"),
    Updates("Updates"),
    About("About"),
}

/** The settings' texts, shared with the tests. */
object SettingsText {
    const val TITLE = "Settings"
    const val BACK = "Back"
    const val SIGN_OUT = "Sign out"
    const val SIGN_OUT_ROW = "Sign out…"

    // The web's `signOutText.ts`.
    const val SIGN_OUT_TITLE = "Sign out?"
    const val SIGN_OUT_BODY = "You'll leave any call you're in, and you'll need to sign in again on this device."
    const val SIGN_OUT_FAILED = "Couldn't sign out. Try again."

    const val RESET = "Reset"
    const val SAVE = "Save changes"
    const val CAREFUL = "Careful — you have unsaved changes"
    const val FIX_FIELDS = "Fix the fields marked above."
    const val TRY_AGAIN = "Try again"

    // Notifications.
    const val NOTIFICATIONS_LOADING = "Loading notification settings"
    const val NOTIFICATIONS_FAILED = "Couldn't load your notification settings."
    const val NOTIFICATIONS_SAVE_FAILED = "Couldn't save. Try again."
    const val NOTIFICATIONS_SAVED = "Notification settings saved"
    const val TIME_ERROR = "Use the 24-hour form, like 22:00."

    // The sections' fields.
    const val GENERAL = "General"
    const val THIS_PHONE = "This phone"
    const val PHONE_NOTIFICATIONS = "Notifications on this phone"
    const val PHONE_NOTIFICATIONS_DESCRIPTION =
        "Notify this phone about messages, mentions and calls. Your other devices aren't changed."
    const val DIRECT_MESSAGES = "Direct messages"
    const val DIRECT_MESSAGES_DESCRIPTION = "Get notified for every direct message."
    const val FRIEND_REQUESTS = "Friend requests"
    const val FRIEND_REQUESTS_DESCRIPTION = "When someone sends you a friend request."
    const val CHANNELS = "Channels"
    const val DEFAULT_FOR_CHANNELS = "Default for channels"
    const val SOUNDS = "Sounds"
    const val NOTIFICATION_SOUNDS = "Notification sounds"
    const val NOTIFICATION_SOUNDS_DESCRIPTION = "Play a sound when a notification arrives."
    const val SOUNDS_IN_ANDROID_SETTINGS = "Sounds in Android settings"
    const val DO_NOT_DISTURB = "Do Not Disturb"
    const val DO_NOT_DISTURB_DESCRIPTION = "No notifications between these times, in this device's time zone."
    const val DO_NOT_DISTURB_ALL_DAY = "No hours set: no notifications all day."
    const val ONE_TIME_ERROR = "Set both times, or neither for all day"
    const val FROM = "From"
    const val UNTIL = "Until"

    // Appearance.
    const val THEMES_LOADING = "Loading themes"
    const val LOAD_FAILED_BODY = "Check your connection and try again."
    const val APPEARANCE_DESCRIPTION = "Pick a color and the app works out the rest. Changes apply as you go."
    const val COLOUR_HELPER = "Any color works: the app keeps text readable on it."
    const val COLOUR_ERROR = "Use a color like #8e75ff."
    const val MODE = "Mode"
    const val MATCH_SYSTEM = "Match system"
    const val MATCH_SYSTEM_DESCRIPTION = "Follow your device's light or dark setting."
    const val COLOUR = "Color"
    const val INTENSITY = "Intensity"
    const val CUSTOM_COLOUR = "Custom color"

    // Privacy: the web's `PrivacySection.tsx` and desktop's `settings/privacy.rs`, verbatim.
    const val REMOTE_CONTENT_LABEL = "Load pictures and previews from other sites"
    const val REMOTE_CONTENT_DESCRIPTION = "Shows link pictures, site icons, GIFs and webhook avatars automatically. Turn this off to keep other sites from seeing your IP address: links then show their text only."
    const val PRIVACY_LOADING = "Loading privacy settings"
    const val PRIVACY_FAILED = "Couldn't load your privacy settings"
    const val PRIVACY_FAILED_BODY = "Check your connection and try again."
    const val PRIVACY_HELD_OFF = "Couldn't save the setting. Pictures from other sites stay off on this device until it saves."
    const val REPLAY_SAVING = "Saving…"
    const val PRIVACY_SAVE_FAILED = "Couldn't save the setting. Try again."

    // Sessions.
    const val SESSIONS_DESCRIPTION = "Every device signed in to your account. Sign out of any you do not recognize."
    const val SESSIONS_LOADING = "Loading sessions"
    const val SESSIONS_FAILED = "Couldn't load your sessions."
    const val ALONE = "You are not signed in anywhere else."
    const val THIS_DEVICE = "This device"
    const val OTHER_DEVICES = "Other devices"
    const val OTHERS_FAILED = "Couldn't sign out the other devices. Try again."
    const val SIGN_OUT_OTHERS = "Sign out of all other devices"
    const val SIGN_OUT_OTHERS_TITLE = "Sign out of all other devices?"
    const val SIGN_OUT_OTHERS_CONFIRM = "Sign out others"

    // Profile.
    const val PROFILE_DESCRIPTION = "How others see you across the app."
    const val PROFILE_LOADING = "Loading your profile"
    const val PROFILE_FAILED = "Couldn't load your profile."
    const val PROFILE_SAVE_FAILED = "Couldn't save your profile. Try again."
    const val PROFILE_SAVED = "Profile saved"
    const val PREVIEW = "Preview"
    const val AVATAR = "Avatar"
    const val BANNER = "Banner"
    const val AVATAR_NAME = "avatar"
    const val BANNER_NAME = "banner"
    const val DISPLAY_NAME = "Display name"
    const val STATUS = "Status"
    const val STATUS_PLACEHOLDER = "What are you up to?"
    const val ABOUT_ME = "About me"
    const val ABOUT_ME_PLACEHOLDER = "Tell others about yourself"

    fun unsaved(changes: Int): String = "$changes unsaved ${if (changes == 1) "change" else "changes"}"

    fun signedOutOf(device: String) = "Signed out of $device"

    fun revokeFailed(device: String) = "Couldn't sign out of $device. Try again."

    fun revokeTitle(device: String) = "Sign out of $device?"

    const val REVOKE_BODY = "That device is signed out and has to sign in again."

    fun othersBody(count: Int) =
        "This signs you out of $count other ${if (count == 1) "device" else "devices"}. You stay signed in here."

    fun othersDone(count: Int) = "Signed out of $count other ${if (count == 1) "device" else "devices"}"

    fun signOutOf(device: String) = "Sign out of $device"

    fun displayNameHelp(username: String) = "Shown instead of your username, @$username."

    fun newPicture(name: String, file: String) = "New $name: $file"

    fun pictureRemoved(name: String) = "The $name is removed when you save."

    fun changePicture(name: String) = "Change $name"

    fun removePicture(name: String) = "Remove $name"
}

/** Settings > About's texts, shared with the tests. */
object AboutText {
    const val TITLE = "About"
    const val APP = "Semaphore Chat"
    const val LICENCE = "License: AGPL-3.0-only"
    const val SOURCE = "Source code"
    const val SOURCE_URL = "https://github.com/semaphore-chat/semaphore-chat"
    const val THIRD_PARTY = "Third-party licenses"
    const val LIBRARIES_TITLE = "Bundled libraries"
    const val LOGGING = "Logging"
    const val DEBUG_LOGGING = "Debug logging"
    const val DEBUG_LOGGING_DESCRIPTION = "Records more detail for 24 hours. Logs stay on this device."
    const val EXPORT_LOGS = "Export logs"
    const val EXPORT_FAILED = "Couldn't export logs. Try again."
    const val DEBUG_FAILED = "Couldn't change debug logging. Try again."

    /** The heading over the full licence texts, below the short list. */
    const val FULL_LICENCES = "Full license texts"

    /** The bundled libraries, in the words the About page lists them. */
    val LIBRARIES = listOf(
        "Jetpack Compose and AndroidX — Apache-2.0",
        "Kotlin — Apache-2.0",
        "LiveKit Android SDK — Apache-2.0",
        "WebRTC — BSD-3-Clause",
        "uniffi — MPL-2.0",
        "Rust crates: see the source repository",
    )

    /** "Version 0.13.0": the list's foot and the About page. */
    fun version(name: String) = "Version $name"
}

/** Settings > About as drawn: the build's version and the logging controls. */
data class AboutModel(
    val version: String,
    val debugLogging: Boolean = false,
    val exporting: Boolean = false,
    val error: String? = null,
)

/** Settings > About's logging actions: the 24-hour debug switch and the log export. */
class AboutActions(
    val onDebugLogging: (Boolean) -> Unit = {},
    val onExportLogs: () -> Unit = {},
    val onDismissError: () -> Unit = {},
)

/**
 * Settings > Privacy as drawn: still loading (neither [ready] nor [failedRead]), a read that
 * failed, or the switch ([on]). [saving] while a save is on its way (the switch waits); [heldOff] after a refused "off"
 * (pictures stay off, "Try again" saves it again); [saveFailed] after any other refused save.
 */
data class PrivacyModel(
    val ready: Boolean = false,
    val failedRead: Boolean = false,
    val on: Boolean = false,
    val saving: Boolean = false,
    val heldOff: Boolean = false,
    val saveFailed: Boolean = false,
    /** "Keep my voice out of replays"; null until core has been read. */
    val replay: ReplayVoiceModel? = null,
)

/**
 * "Keep my voice out of replays" as core has it (`ReplayVoiceSetting`), with its words. Not
 * [available] until loaded, or on a server that doesn't know it. [on] isn't saved while
 * [saving]. [problem]: why it can't be used, or that the last choice wasn't saved.
 */
data class ReplayVoiceModel(
    val label: String,
    val note: String,
    val available: Boolean = false,
    val on: Boolean = false,
    val saving: Boolean = false,
    val problem: String? = null,
)

class PrivacyActions(
    val onSet: (Boolean) -> Unit = {},
    val onRetrySave: () -> Unit = {},
    val onRetryRead: () -> Unit = {},
    val onKeepVoiceOut: (Boolean) -> Unit = {},
)

/** A result said above a section's content, until dismissed (the web's toasts). */
data class SettingsNotice(val text: String, val positive: Boolean)

/** The signed-in account, on the list's first card. */
data class SettingsAccount(val id: String, val name: String, val username: String, val avatarFileId: String? = null, val status: String? = null)

// ----- notifications -------------------------------------------------------------------------------

/** The default level for channels (the web's `LEVEL_OPTIONS`; core's `Muted` is "Nothing"). */
enum class ChannelLevel(val label: String, val description: String) {
    All("All messages", "Get notified for every message in channels."),
    Mentions("Only @mentions", "Only get notified when someone mentions you."),
    Nothing("Nothing", "No channel notifications. You can still choose per channel."),
}

/** The fields the form edits (the web's `NotificationSettingsValues`); every one is always set. */
data class NotificationValues(
    val dmNotifications: Boolean = true,
    val channelLevel: ChannelLevel = ChannelLevel.Mentions,
    val playSound: Boolean = true,
    val doNotDisturb: Boolean = false,
    /** Both empty: no hours are set, so Do Not Disturb is on all day. */
    val dndStart: String = "",
    val dndEnd: String = "",
    /** Null: the server has no such setting, so it has no switch. */
    val friendRequests: Boolean? = null,
) {
    val noHours: Boolean get() = dndStart.isEmpty() && dndEnd.isEmpty()

    /** How many fields differ from [saved] ("2 unsaved changes"). */
    fun changesFrom(saved: NotificationValues): Int = listOf(
        dmNotifications != saved.dmNotifications,
        channelLevel != saved.channelLevel,
        playSound != saved.playSound,
        doNotDisturb != saved.doNotDisturb,
        dndStart != saved.dndStart,
        dndEnd != saved.dndEnd,
        friendRequests != saved.friendRequests,
    ).count { it }

    /** The Do Not Disturb times to mark as wrong: only while the window applies. */
    val startError: String? get() = timeError(dndStart)
    val endError: String? get() = timeError(dndEnd)
    val valid: Boolean get() = startError == null && endError == null

    private fun timeError(time: String): String? = when {
        !doNotDisturb || noHours || validTime(time) -> null
        time.isEmpty() -> SettingsText.ONE_TIME_ERROR
        else -> SettingsText.TIME_ERROR
    }
}

const val DEFAULT_DND_START = "22:00"
const val DEFAULT_DND_END = "08:00"

private val TIME = Regex("([01][0-9]|2[0-3]):[0-5][0-9]")

/** `HH:mm`, 24-hour, as core takes it. */
fun validTime(text: String): Boolean = TIME.matches(text)

/** The notification form: the draft, and what the bar needs to say (the web's `useNotificationSettingsForm`). */
data class NotificationsForm(
    val values: NotificationValues = NotificationValues(),
    val dirty: Boolean = false,
    val changes: Int = 0,
    val saving: Boolean = false,
    val saveFailed: Boolean = false,
    /** Back was pressed with unsaved changes: the bar says "Careful". */
    val flagged: Boolean = false,
    /** "Notification settings saved", until the next edit. */
    val notice: SettingsNotice? = null,
)

class NotificationsActions(
    val onChange: (NotificationValues) -> Unit = {},
    /** "Notifications on this phone": at once, apart from the form. */
    val onPhoneNotifications: (Boolean) -> Unit = {},
    val onReset: () -> Unit = {},
    val onSave: () -> Unit = {},
    val onRetry: () -> Unit = {},
    /** Back was pressed with unsaved changes: the bar is flagged and the section stays. */
    val onFlag: () -> Unit = {},
    /** Opens this app's notification settings, where per-channel sounds live. */
    val onOpenSystemSettings: () -> Unit = {},
)

// ----- profile -------------------------------------------------------------------------------------

/** The server's limits (`UpdateProfileDto`; the web's `PROFILE_LIMITS`). */
object ProfileLimits {
    const val DISPLAY_NAME = 32
    const val STATUS = 128
    const val BIO = 500
}

/** What the server takes as an avatar or banner (the web's `PICTURE_TYPES`, `PICTURE_MAX_BYTES`). */
object PictureRules {
    val TYPES = listOf("image/jpeg", "image/png", "image/gif", "image/webp")
    const val MAX_BYTES = 10L * 1024 * 1024
    const val TOO_LARGE = "Pick an image of 10 MB or less."

    /** Why a picked file can't be a picture, or null when it can (the web's `checkPicture`). */
    fun problem(mimeType: String, sizeBytes: Long?): String? = when {
        mimeType !in TYPES -> "Pick a JPEG, PNG, GIF or WebP image."
        sizeBytes != null && sizeBytes > MAX_BYTES -> TOO_LARGE
        else -> null
    }
}

enum class ProfileField { DisplayName, Status, Bio }

data class ProfileDraft(val displayName: String = "", val status: String = "", val bio: String = "") {
    operator fun get(field: ProfileField): String = when (field) {
        ProfileField.DisplayName -> displayName
        ProfileField.Status -> status
        ProfileField.Bio -> bio
    }

    fun with(field: ProfileField, value: String): ProfileDraft = when (field) {
        ProfileField.DisplayName -> copy(displayName = value)
        ProfileField.Status -> copy(status = value)
        ProfileField.Bio -> copy(bio = value)
    }
}

/** Which fields are wrong, and why (the web's `validateProfile`). */
fun validateProfile(draft: ProfileDraft): Map<ProfileField, String> = buildMap {
    val name = draft.displayName.trim()
    if (name.isEmpty()) {
        put(ProfileField.DisplayName, "Enter a display name.")
    } else if (name.length > ProfileLimits.DISPLAY_NAME) {
        put(ProfileField.DisplayName, "Use ${ProfileLimits.DISPLAY_NAME} characters or fewer.")
    }
    if (draft.status.length > ProfileLimits.STATUS) put(ProfileField.Status, "Use ${ProfileLimits.STATUS} characters or fewer.")
    if (draft.bio.length > ProfileLimits.BIO) put(ProfileField.Bio, "Use ${ProfileLimits.BIO} characters or fewer.")
}

/** What the draft does to one picture. */
enum class PictureKind { Keep, Remove, Replace }

/** A picture's part of the form: what is chosen, whether one is saved, and the picked file's name. */
data class PictureState(
    val kind: PictureKind = PictureKind.Keep,
    /** A picture is saved on the account. */
    val saved: Boolean = false,
    val fileName: String? = null,
) {
    /** A picture shows now (saved, or picked): Remove is offered. */
    val shown: Boolean get() = kind == PictureKind.Replace || (kind == PictureKind.Keep && saved)
}

data class ProfileForm(
    val id: String = "",
    val username: String = "",
    val draft: ProfileDraft = ProfileDraft(),
    val errors: Map<ProfileField, String> = emptyMap(),
    val avatar: PictureState = PictureState(),
    val banner: PictureState = PictureState(),
    /** The saved avatar's file id: the preview draws it while it is kept. */
    val avatarFileId: String? = null,
    /** The picked, unsaved avatar, once decoded: the preview draws it while it is the pick. */
    val pickedAvatar: ImageBitmap? = null,
    val dirty: Boolean = false,
    val changes: Int = 0,
    val saving: Boolean = false,
    /** The image going up while saving, "Uploading your avatar…", or null. */
    val uploading: String? = null,
    val saveError: String? = null,
    /** A picked file the rules refuse, said under its picker. */
    val avatarProblem: String? = null,
    val bannerProblem: String? = null,
    val flagged: Boolean = false,
    /** "Profile saved", until the next edit. */
    val notice: SettingsNotice? = null,
)

enum class Picture { Avatar, Banner }

class ProfileActions(
    val onChange: (ProfileField, String) -> Unit = { _, _ -> },
    val onPick: (Picture) -> Unit = {},
    val onRemove: (Picture) -> Unit = {},
    val onReset: () -> Unit = {},
    val onSave: () -> Unit = {},
    val onRetry: () -> Unit = {},
    val onFlag: () -> Unit = {},
)

// ----- appearance ----------------------------------------------------------------------------------

enum class ModeChoice(val label: String) { Light("Light"), Dark("Dark") }

enum class IntensityChoice(val label: String, val description: String) {
    Minimal("Minimal", "Backgrounds stay close to gray."),
    Balanced("Balanced", "A soft tint of your color in the backgrounds."),
    Vibrant("Vibrant", "A clear tint of your color everywhere."),
}

/** One of the old shell's named accents, as a ready-made colour (the web's `ACCENT_SWATCHES`). */
data class AccentSwatch(val name: String, val hex: String)

val ACCENT_SWATCHES: List<AccentSwatch> = listOf(
    AccentSwatch("Teal", "#0d9488"),
    AccentSwatch("Blue", "#3b82f6"),
    AccentSwatch("Indigo", "#6366f1"),
    AccentSwatch("Purple", "#8b5cf6"),
    AccentSwatch("Rose", "#f43f5e"),
    AccentSwatch("Red", "#ef4444"),
    AccentSwatch("Orange", "#f97316"),
    AccentSwatch("Amber", "#f59e0b"),
    AccentSwatch("Lime", "#84cc16"),
    AccentSwatch("Emerald", "#10b981"),
    AccentSwatch("Cyan", "#06b6d4"),
    AccentSwatch("Slate", "#64748b"),
)

private val HEX = Regex("#[0-9a-fA-F]{6}")

/** `#rrggbb`, which is all core takes. */
fun validColour(text: String): Boolean = HEX.matches(text.trim())

/** Whether the server's appearance is here to show. */
enum class AppearanceLoad { Loading, Failed, Ready }

/** The Custom controls under a grid: what they show ([strength] is the tint in hundredths). */
data class ThemeCustomModel(
    val background: String,
    val accent: String,
    val strength: String,
    val shade: String,
    val shades: List<SelectOption>,
    /** A look is stored, so there is something to reset. */
    val stored: Boolean = false,
    val accentNote: String? = null,
)

/** One mode's grid ([selected] the marked tile's key) and what goes under it. */
data class ThemeGridModel(
    val mode: ModeChoice,
    val tiles: List<ThemeOption>,
    val selected: String? = null,
    /** "Start from this theme" is offered: a named theme is marked. */
    val canStart: Boolean = false,
    val copyNote: String? = null,
    val custom: ThemeCustomModel? = null,
)

/** The grids in the order shown, and the strengths to choose from. */
data class ThemesModel(val grids: List<ThemeGridModel>, val strengths: List<RadioOption>)

/** A change of one Custom control. */
sealed interface CustomChange {
    data class Background(val hex: String) : CustomChange
    data class Accent(val hex: String) : CustomChange
    data class Strength(val value: String) : CustomChange
    data class Shade(val value: String) : CustomChange
}

/**
 * The appearance as the section shows it. [mode] is the mode in effect (the system's while
 * [matchSystem]). [themes] is null on a server without them, which keeps one color and intensity.
 */
data class AppearanceModel(
    val mode: ModeChoice = ModeChoice.Dark,
    val matchSystem: Boolean = false,
    val colourHex: String = "#8b5cf6",
    val intensity: IntensityChoice = IntensityChoice.Minimal,
    val load: AppearanceLoad = AppearanceLoad.Ready,
    val saveFailed: Boolean = false,
    val themes: ThemesModel? = null,
)

class AppearanceActions(
    val onMode: (ModeChoice) -> Unit = {},
    val onMatchSystem: (Boolean) -> Unit = {},
    val onColour: (String) -> Unit = {},
    val onIntensity: (IntensityChoice) -> Unit = {},
    val onTheme: (ModeChoice, String) -> Unit = { _, _ -> },
    val onStart: (ModeChoice) -> Unit = {},
    val onCustom: (ModeChoice, CustomChange) -> Unit = { _, _ -> },
    val onReset: (ModeChoice) -> Unit = {},
    val onRetrySave: () -> Unit = {},
    val onRetryRead: () -> Unit = {},
)

// ----- voice & video -------------------------------------------------------------------------------

/** How the mic decides when to send (the engine's `InputMode`, with the section's words). */
enum class InputModeChoice(val label: String, val description: String) {
    VoiceActivity("Voice activity", "Your mic opens by itself when you speak."),
    PushToTalk("Push to talk", "Your mic opens only while you hold the talk button in a call."),
}

/** The mic's encoding, with desktop's labels and descriptions (`settings/voice.rs`). */
enum class MicQualityChoice(val label: String, val description: String) {
    Standard("Standard (48 kbps)", "Clear speech with the least bandwidth."),
    High("High (96 kbps)", "Transparent voice. Recommended."),
    Music("Music (128 kbps)", "For instruments and music: highest bitrate, never gates silence."),
}

/**
 * Settings > Voice & video as the section shows it: what applies on a phone (no push to talk, no
 * device pickers: Android routes audio, and the call's output button picks the speaker).
 * [level] is the mic's level now, 0..100, or null outside a call; [sending] is its gate's state.
 */
/** The listener's "Play entrance sounds" switch, in core's words. */
data class EntranceSwitch(val label: String, val help: String, val on: Boolean = true)

data class VoiceSettingsModel(
    val noiseSuppression: Boolean = true,
    val echoCancellation: Boolean = true,
    val autoGain: Boolean = true,
    val sensitivity: Int = 0,
    val inputVolume: Int = 100,
    val outputVolume: Int = 100,
    val micQuality: MicQualityChoice = MicQualityChoice.High,
    val dataSaver: Boolean = false,
    /** How loud soundboard sounds play, 0 to 100; 0 is off. */
    val soundboardVolume: Int = 100,
    /** "Play entrance sounds", under the soundboard volume; null draws none. */
    val entrance: EntranceSwitch? = null,
    /** Voice activity sends on its own; push to talk sends only while the call bar's button is held. */
    val inputMode: InputModeChoice = InputModeChoice.VoiceActivity,
    val level: Float? = null,
    /** Whether the mic's gate is sending now (its own state: hysteresis and hangover included). */
    val sending: Boolean = false,
    /** The call sounds this phone plays (#1183). */
    val callSounds: CallSoundsModel = CallSoundsModel(),
    /**
     * DM calls go through the phone's call system (Telecom, #1008). Null hides the row: Telecom
     * did not register.
     */
    val telecom: Boolean? = null,
    /** The mic and camera test on this page; [level] and [sending] are its own while it runs. */
    val test: DeviceTestModel = DeviceTestModel(),
)

/** Why a test could not start. */
/** [Busy]: something else (a call of any kind) has the phone's audio. */
enum class TestProblem { Denied, Failed, Busy }

/** Settings > Voice & video's mic and camera test, before a call. Nothing is recorded or sent. */
data class DeviceTestModel(
    val micOn: Boolean = false,
    val micProblem: TestProblem? = null,
    val cameraOn: Boolean = false,
    /** The preview's frames, while the camera test runs. */
    val video: VideoSurface? = null,
    val front: Boolean = true,
    /** The phone has a front and a back camera. */
    val canFlip: Boolean = false,
    val cameraProblem: TestProblem? = null,
    /** A call rings or runs: it has the mic and camera, so neither is tested. */
    val inCall: Boolean = false,
)

/**
 * A row of the call sounds, desktop's `CueRow` without its incoming-call row (on a phone the ring
 * is the phone's own ringtone, which follows the ringer mode) and without disconnected (a phone
 * plays nothing once a call is over). [key] is the stored name.
 */
enum class CallSoundRow(val key: String, val label: String) {
    JoinLeave("join-leave", "Someone joins or leaves"),
    // Stored as desktop's row; a phone plays no sound once a call is over, so only joining's here.
    Connected("connection", "You join a call"),
    MicMuted("mic-muted", "Mic muted"),
    MicUnmuted("mic-unmuted", "Mic unmuted"),
    Undeafened("undeafened", "Undeafened"),
    Camera("camera", "Camera on and off"),
    // Desktop's row also has a failed join; on a phone that makes no sound (its call is over as it would play).
    Errors("errors", "Muted by a moderator"),
    ;

    companion object {
        fun fromKey(key: String): CallSoundRow? = entries.firstOrNull { it.key == key }
    }
}

/**
 * The call sounds on this phone: one switch for all of them ([enabled]), the rows switched off
 * ([off]) and how loud they are ([volume], 0 to 100). All on and full by default, as on desktop.
 */
data class CallSoundsModel(
    val enabled: Boolean = true,
    val off: Set<CallSoundRow> = emptySet(),
    val volume: Int = 100,
) {
    /** Whether a row's sound plays: the switch is on and the row is. */
    fun plays(row: CallSoundRow): Boolean = enabled && row !in off
}

class VoiceSettingsActions(
    val onNoiseSuppression: (Boolean) -> Unit = {},
    val onEchoCancellation: (Boolean) -> Unit = {},
    val onAutoGain: (Boolean) -> Unit = {},
    val onSensitivity: (Int) -> Unit = {},
    val onInputVolume: (Int) -> Unit = {},
    val onOutputVolume: (Int) -> Unit = {},
    val onMicQuality: (MicQualityChoice) -> Unit = {},
    val onDataSaver: (Boolean) -> Unit = {},
    val onSoundboardVolume: (Int) -> Unit = {},
    val onEntranceSounds: (Boolean) -> Unit = {},
    val onInputMode: (InputModeChoice) -> Unit = {},
    val onCallSounds: (Boolean) -> Unit = {},
    val onCallSound: (CallSoundRow, Boolean) -> Unit = { _, _ -> },
    val onCallSoundsVolume: (Int) -> Unit = {},
    /** A row's play button. False: the phone's ringer or Do Not Disturb kept it silent. */
    val onPreviewCallSound: (CallSoundRow) -> Boolean = { true },
    val onTelecom: (Boolean) -> Unit = {},
    /** Starts the test, or stops the one running. */
    val onMicTest: () -> Unit = {},
    val onCameraTest: () -> Unit = {},
    val onFlipCamera: () -> Unit = {},
    /** Android's page for this app, where a refused permission is allowed. */
    val onAppSettings: () -> Unit = {},
)

/** The voice section's texts, shared with the tests. */
object VoiceSettingsText {
    const val PROCESSING = "Voice processing"
    const val NOISE = "Noise suppression"
    const val NOISE_DESCRIPTION = "Filters out steady background noise."
    const val ECHO = "Echo cancellation"
    const val ECHO_DESCRIPTION = "Stops others hearing themselves through your speaker."
    const val ECHO_OFF_WARNING = "With echo cancellation off, others may hear themselves when you're on speaker."
    const val AUTO_GAIN = "Automatic gain control"
    const val AUTO_GAIN_DESCRIPTION = "Keeps your voice at a steady volume."
    const val INPUT_MODE = "Input mode"
    const val PUSH_TO_TALK_HINT =
        "In a call, hold the talk button on the call bar to speak. A muted mic stays muted."
    const val SENSITIVITY = "Input sensitivity"
    const val THRESHOLD = "Threshold"
    const val SENSITIVITY_DESCRIPTION = "Your mic sends only while your voice is louder than this. At 0 it always sends."
    const val NO_LEVEL = "Test your mic to see its level."
    const val MIC_TEST = "Mic test"
    const val TEST_MIC = "Test mic"
    const val STOP_MIC = "Stop mic test"
    const val CAMERA_TEST = "Camera test"
    const val TEST_CAMERA = "Test camera"
    const val STOP_CAMERA = "Stop camera test"
    const val FLIP = "Flip camera"
    const val TEST_PRIVATE = "Nothing is recorded or sent."
    const val TEST_IN_CALL = "You can't test this during a call."
    const val MIC_DENIED = "Semaphore isn't allowed to use the microphone. Allow it in the app's permissions."
    const val CAMERA_DENIED = "Semaphore isn't allowed to use the camera. Allow it in the app's permissions."
    const val MIC_FAILED = "Couldn't start the microphone."
    const val CAMERA_FAILED = "Couldn't start the camera."
    const val OPEN_APP_SETTINGS = "Open app settings"
    const val VOLUME = "Volume"
    const val INPUT_VOLUME = "Input volume"
    const val OUTPUT_VOLUME = "Output volume"
    const val QUALITY = "Microphone quality"
    const val QUALITY_NOTE = "Applies the next time you join a call."
    const val VIDEO = "Video"
    const val DATA_SAVER = "Data saver on metered connections"
    const val SOUNDBOARD_VOLUME = "Soundboard volume"
    const val SOUNDBOARD_OFF = "Off"
    const val DATA_SAVER_DESCRIPTION = "Mobile data and hotspots: your camera sends at 360p."
    const val SENDING = "Sending"
    const val GATED = "Too quiet to send"
    const val DM_CALLS = "DM calls"
    const val TELECOM = "Use the phone's call system"
    const val TELECOM_DESCRIPTION = "Answer from a headset, car or watch. A cellular call puts your DM call on hold."
    const val CALL_SOUNDS = "Call sounds"
    const val PLAY_CALL_SOUNDS = "Play call sounds"
    const val CALL_SOUNDS_VOLUME = "Call sounds volume"
    const val PREVIEW_SILENT = "No sound: your phone is on silent, vibrate or Do Not Disturb."

    /** A row's play button, as desktop names it. */
    fun preview(row: CallSoundRow): String = "Play ${row.label}"
    const val CALL_SOUNDS_DESCRIPTION = "Short sounds in the call's audio, at the call's volume."

    fun level(level: Int) = "Mic level $level"

    fun sensitivityValue(value: Int) = if (value == 0) "Off" else value.toString()

    fun percent(value: Int) = "$value%"
}

// ----- sessions ------------------------------------------------------------------------------------

data class SessionItem(
    val id: String,
    val name: String,
    /** "Active 5 minutes ago · 203.0.113.7" */
    val detail: String,
    val current: Boolean = false,
)

/** What the open confirm is about. */
sealed interface SessionConfirm {
    val busy: Boolean
    val error: String?

    data class One(val id: String, val device: String, override val busy: Boolean = false, override val error: String? = null) : SessionConfirm

    data class Others(val count: Int, override val busy: Boolean = false, override val error: String? = null) : SessionConfirm
}

/** "Sign-in methods" on a server with a sign-in provider; every sentence is core's. */
data class SignInMethodsModel(
    val title: String,
    val content: Load<SignInMethodsContent>,
    /** The alert's title when the read failed. */
    val failed: String,
)

data class SignInMethodsContent(
    val passwordLine: String,
    val providerLabel: String,
    val providerLine: String,
    /** The provider row's tag; null when the account isn't connected. */
    val connected: String? = null,
    /** Why the connection can't be changed. */
    val note: String? = null,
    val changeLabel: String,
    /** The web page that changes it; null when there is nothing to change there. */
    val changeUrl: String? = null,
)

data class SessionsModel(
    val sessions: Load<List<SessionItem>> = Load.Loading,
    val confirm: SessionConfirm? = null,
    val notice: SettingsNotice? = null,
    /** Null on a server without a sign-in provider. */
    val signIn: SignInMethodsModel? = null,
) {
    val others: List<SessionItem> get() = (sessions as? Load.Ready)?.value.orEmpty().filter { !it.current }
}

class SessionsActions(
    val onAskRevoke: (String) -> Unit = {},
    val onAskRevokeOthers: () -> Unit = {},
    val onConfirm: () -> Unit = {},
    val onCancel: () -> Unit = {},
    val onDismissNotice: () -> Unit = {},
    val onRetry: () -> Unit = {},
    /** "Change in browser" under the sign-in methods. */
    val onChangeSignIn: (String) -> Unit = {},
)

/**
 * "5 minutes ago" as date-fns' `formatDistanceToNow(…, { addSuffix: true })` says it, which the
 * web's sessions list uses (so the two clients word an age alike).
 */
fun distanceAgo(nowMs: Long, thenMs: Long): String {
    val seconds = ((nowMs - thenMs).coerceAtLeast(0) / 1000.0)
    val minutes = Math.round(seconds / 60.0)
    val words = when {
        minutes < 1 -> if (seconds < 30) "less than a minute" else "1 minute"
        minutes < 2 -> "1 minute"
        minutes < 45 -> "$minutes minutes"
        minutes < 90 -> "about 1 hour"
        minutes < 1440 -> "about ${Math.round(minutes / 60.0)} hours"
        minutes < 2520 -> "1 day"
        minutes < 43200 -> "${Math.round(minutes / 1440.0)} days"
        minutes < 86400 -> Math.round(minutes / 43200.0).let { "about $it ${if (it == 1L) "month" else "months"}" }
        else -> {
            val months = Math.round(minutes / 43200.0)
            if (months < 12) {
                "$months months"
            } else {
                val years = months / 12
                when (months % 12) {
                    in 0..2 -> "about $years ${if (years == 1L) "year" else "years"}"
                    in 3..8 -> "over $years ${if (years == 1L) "year" else "years"}"
                    else -> "almost ${years + 1} years"
                }
            }
        }
    }
    return "$words ago"
}

/** A session's second line: its age, and where it signed in from. */
fun sessionDetail(nowMs: Long, lastUsedMs: Long, ip: String?): String {
    val active = "Active ${distanceAgo(nowMs, lastUsedMs)}"
    return if (ip.isNullOrBlank()) active else "$active · $ip"
}

// ----- sign out ------------------------------------------------------------------------------------

/** Where signing out stands, behind its confirm. */
sealed interface SignOutPhase {
    data object Idle : SignOutPhase
    data object Confirming : SignOutPhase
    data object Working : SignOutPhase
    data class Failed(val message: String) : SignOutPhase

    /** Core asks what happens to this device's encryption keys. */
    data class Keys(
        /** Why it asks. */
        val warning: String?,
        /** The recovery key is not finished. */
        val notReady: String? = null,
        /** What the last try came to. */
        val line: String? = null,
        val busy: SignOutChoice? = null,
        val keep: String,
        val delete: String,
        val cancel: String,
        /** How long the choices rest after they are first drawn. */
        val rest: Long = 0,
    ) : SignOutPhase

    /** The keys are being deleted and it is not done. [tryAgain]: its button, once it is offered. */
    data class Deleting(val line: String, val tryAgain: String? = null) : SignOutPhase

    /** What became of the keys, where nothing is left to choose. */
    data class Said(val line: String, val done: String) : SignOutPhase
}

enum class SignOutChoice { Keep, Delete }

val SignOutPhase.open: Boolean get() = this !is SignOutPhase.Idle
