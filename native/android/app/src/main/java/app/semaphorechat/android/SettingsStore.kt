// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.ThemeOption
import app.semaphorechat.android.screens.AppearanceLoad
import app.semaphorechat.android.screens.AppearanceModel
import app.semaphorechat.android.screens.CustomChange
import app.semaphorechat.android.screens.DEFAULT_DND_END
import app.semaphorechat.android.screens.DEFAULT_DND_START
import app.semaphorechat.android.screens.IntensityChoice
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.ModeChoice
import app.semaphorechat.android.screens.NotificationValues
import app.semaphorechat.android.screens.NotificationsForm
import app.semaphorechat.android.screens.Picture
import app.semaphorechat.android.screens.PictureKind
import app.semaphorechat.android.screens.PictureRules
import app.semaphorechat.android.screens.PictureState
import app.semaphorechat.android.screens.ProfileDraft
import app.semaphorechat.android.screens.ProfileField
import app.semaphorechat.android.screens.ProfileForm
import app.semaphorechat.android.screens.SessionConfirm
import app.semaphorechat.android.screens.SessionItem
import app.semaphorechat.android.screens.SessionsModel
import app.semaphorechat.android.screens.SignInMethodsContent
import app.semaphorechat.android.screens.SignInMethodsModel
import app.semaphorechat.android.screens.SettingsNotice
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.SettingsText
import app.semaphorechat.android.screens.SignOutChoice
import app.semaphorechat.android.screens.SignOutPhase
import app.semaphorechat.android.screens.ThemeCustomModel
import app.semaphorechat.android.screens.ThemeGridModel
import app.semaphorechat.android.screens.ThemesModel
import app.semaphorechat.android.screens.sessionDetail
import app.semaphorechat.android.screens.validTime
import app.semaphorechat.android.screens.validateProfile
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import android.graphics.BitmapFactory
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.semaphore.E2eeAnswer
import uniffi.semaphore.Appearance
import uniffi.semaphore.AppearancePatch
import uniffi.semaphore.AppearanceView
import uniffi.semaphore.CoreException
import uniffi.semaphore.DraftFile
import uniffi.semaphore.ImageChange
import uniffi.semaphore.LoadState
import uniffi.semaphore.NotificationSettings
import uniffi.semaphore.NotificationSettingsPatch
import uniffi.semaphore.NotificationSettingsView
import uniffi.semaphore.ProfileEditView
import uniffi.semaphore.ProfilePatch
import uniffi.semaphore.ProfileView
import uniffi.semaphore.Rgb
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionsView
import uniffi.semaphore.SignInMethodsView
import uniffi.semaphore.SignInWords
import uniffi.semaphore.ThemeMode
import uniffi.semaphore.customLookPatch
import uniffi.semaphore.shadeChoices
import uniffi.semaphore.signInWords
import uniffi.semaphore.ViewKey
import uniffi.semaphore.strengthChoices
import uniffi.semaphore.themeGrid
import uniffi.semaphore.themePickPatch
import app.semaphorechat.android.screens.ReplayVoiceModel
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.delay
import uniffi.semaphore.E2eeSignOut

/** The calls the settings make on core; a fake in the unit tests. */
interface SettingsBackend {
    fun notificationSettings(): NotificationSettingsView
    suspend fun updateNotificationSettings(patch: NotificationSettingsPatch)
    fun sessions(): SessionsView
    /** "Sign-in methods"; null on a server without a sign-in provider. */
    fun signInMethods(): SignInMethodsModel?
    suspend fun revokeSession(id: String)
    suspend fun revokeOtherSessions(): UInt
    fun appearance(): AppearanceView
    suspend fun updateAppearance(patch: AppearancePatch)
    suspend fun retryAppearanceSave()
    fun retryAppearanceRead()
    fun profile(userId: String): ProfileView
    fun profileEdit(): ProfileEditView
    suspend fun updateProfile(patch: ProfilePatch)
    suspend fun signOut()
    /** "Keep my voice out of replays"; null where there is no such setting to show. */
    fun replayVoice(): ReplayVoiceModel? = null
    suspend fun setKeepVoiceOut(on: Boolean) {}
    /** Reads it again from the server: it may have been changed on another device. */
    fun refreshReplayVoice() {}
}

/** [SettingsBackend] over core. */
class CoreSettings(private val core: SemaphoreCoreInterface) : SettingsBackend {
    override fun notificationSettings() = core.notificationSettings()
    override suspend fun updateNotificationSettings(patch: NotificationSettingsPatch) = core.updateNotificationSettings(patch)
    override fun sessions() = core.sessions()
    override fun signInMethods() = core.signInMethods().let { if (it.shown) signInMethodsModel(it, signInWords()) else null }
    override suspend fun revokeSession(id: String) = core.revokeSession(id)
    override suspend fun revokeOtherSessions() = core.revokeOtherSessions()
    override fun appearance() = core.appearance()
    override suspend fun updateAppearance(patch: AppearancePatch) = core.updateAppearance(patch)
    override suspend fun retryAppearanceSave() = core.retryAppearanceSave()
    override fun retryAppearanceRead() = core.retryFailed()
    override fun profile(userId: String) = core.profile(userId)
    override fun profileEdit() = core.profileEdit()
    override suspend fun updateProfile(patch: ProfilePatch) = core.updateProfile(patch)
    override suspend fun signOut() = core.signOut()
    override fun replayVoice() = core.replayVoiceSetting().let {
        ReplayVoiceModel(it.label, it.note, available = it.available, on = it.on, saving = it.saving, problem = it.problem)
    }
    override suspend fun setKeepVoiceOut(on: Boolean) = core.setKeepVoiceOutOfReplays(on)
    override fun refreshReplayVoice() = core.refreshReplayVoiceSetting()
}

// ----- notifications -------------------------------------------------------------------------------

/** Core's settings as the form's values (the web's `valuesFromServer`). */
fun notificationValues(settings: NotificationSettings): NotificationValues = NotificationValues(
    dmNotifications = settings.dmNotifications,
    friendRequests = settings.friendRequests,
    channelLevel = channelLevel(settings.defaultLevel),
    playSound = settings.playSound,
    doNotDisturb = settings.dnd,
    dndStart = settings.dndStart.orEmpty(),
    dndEnd = settings.dndEnd.orEmpty(),
)

/**
 * The patch that saves [values] over [saved]: every field set, except the Do Not Disturb hours, which go only when one changed or the switch was
 * turned on (no hours means all day, which saving something else must not undo). They go as a pair:
 * [saved] can be older than the server's, and one time alone also means all day there. An emptied
 * time is sent as "", which clears it. The device's [timezone] goes only with hours that are sent, or
 * when hours are stored without one ([savedTimezone]), as on desktop: saving another setting on a
 * phone abroad must not move the hours there.
 */
fun notificationPatch(values: NotificationValues, saved: NotificationValues, savedTimezone: String?, timezone: String): NotificationSettingsPatch {
    val sendHours = values.dndStart != saved.dndStart || values.dndEnd != saved.dndEnd ||
        (values.doNotDisturb && !saved.doNotDisturb)
    return NotificationSettingsPatch(
        // The account's "Desktop notifications": the phone has its own switch ([PushController]).
        desktopEnabled = null,
        playSound = values.playSound,
        // The sound belongs to Android's channel settings; leave the account's choice alone.
        sound = null,
        dnd = values.doNotDisturb,
        dndStart = values.dndStart.takeIf { sendHours },
        dndEnd = values.dndEnd.takeIf { sendHours },
        dndTimezone = timezone.takeIf { (sendHours || savedTimezone.isNullOrEmpty()) && values.dndStart.isNotEmpty() },
        defaultLevel = notifyLevel(values.channelLevel),
        dmNotifications = values.dmNotifications,
        friendRequests = values.friendRequests,
    )
}

/**
 * [next] with the hours the Do Not Disturb switch implies, as desktop's `set_dnd`: turning it on
 * fresh fills 22:00 to 08:00, and turning that back off before saving empties them again. A saved
 * all-day Do Not Disturb is never given hours.
 */
private fun switchedHours(previous: NotificationValues, next: NotificationValues, saved: NotificationValues): NotificationValues = when {
    next.doNotDisturb == previous.doNotDisturb -> next
    next.doNotDisturb && !saved.doNotDisturb && next.noHours ->
        next.copy(dndStart = DEFAULT_DND_START, dndEnd = DEFAULT_DND_END)
    !next.doNotDisturb && saved.noHours && next.dndStart == DEFAULT_DND_START && next.dndEnd == DEFAULT_DND_END ->
        next.copy(dndStart = "", dndEnd = "")
    else -> next
}

/** Hidden with Do Not Disturb off, hours that can't be sent (core refuses them) go back to the saved ones. */
private fun sendable(values: NotificationValues, saved: NotificationValues): NotificationValues {
    val fine = values.doNotDisturb || values.noHours || (validTime(values.dndStart) && validTime(values.dndEnd))
    return if (fine) values else values.copy(dndStart = saved.dndStart, dndEnd = saved.dndEnd)
}

/**
 * Settings > Notifications' form, as the web's `useNotificationSettingsForm`: a draft over the
 * saved values. A new read replaces a clean draft (it follows core) and keeps a dirty one; while a
 * save is on its way reads are left alone (core shows the sent values at once and takes them back
 * if the server refuses, which must not eat the draft). Reset puts the saved values back, Save
 * sends the draft; a failure keeps it, says so, and the next edit starts over.
 */
class NotificationsStore(
    private val backend: SettingsBackend,
    private val scope: CoroutineScope,
    private val timezone: () -> String,
    /** Runs work on [CoreStore]'s collector, after every event core has sent so far (inline without one). */
    private val onCollector: (() -> Unit) -> Unit = { it() },
) {
    private val lock = Any()
    private val state = MutableStateFlow<Load<NotificationsForm>>(Load.Loading)
    private var saved: NotificationValues? = null
    private var savedTimezone: String? = null
    private var draft = NotificationValues()
    private var saving = false
    private var saveFailed = false
    private var flagged = false
    private var notice: SettingsNotice? = null
    private var failure: String? = null

    @Volatile
    var watched = false
        private set

    val form: StateFlow<Load<NotificationsForm>> = state

    fun open() {
        watched = true
    }

    /** The section went off screen without being left: a recreation keeps the draft for the return. */
    fun hide() {
        watched = false
    }

    /** The section was left: the draft goes, as the web's section drops it when it unmounts. */
    fun close(): Unit = synchronized(lock) {
        watched = false
        saved?.let { draft = it }
        flagged = false
        saveFailed = false
        notice = null
        publish()
    }

    /** Drops everything: another account's. */
    fun reset(): Unit = synchronized(lock) {
        watched = false
        saved = null
        savedTimezone = null
        draft = NotificationValues()
        saving = false
        saveFailed = false
        flagged = false
        notice = null
        failure = null
        state.value = Load.Loading
    }

    /** Reads core's view (on the collector, once the section is shown). */
    fun read() {
        if (!watched) return
        val view = backend.notificationSettings()
        synchronized(lock) {
            // Hidden while the view was read: another screen's state, not this one's to publish.
            if (!watched) return
            if (saving) return
            when (val load = view.state) {
                is LoadState.Failed -> failure = if (saved == null) viewErrorText(load.error) else null
                LoadState.Loading -> if (saved == null) failure = null
                LoadState.Ready -> {
                    val loaded = notificationValues(view.settings)
                    val before = saved
                    if (before == null || draft == before) draft = loaded
                    saved = loaded
                    savedTimezone = view.settings.dndTimezone
                    failure = null
                }
            }
            publish()
        }
    }

    fun change(values: NotificationValues): Unit = synchronized(lock) {
        val before = saved
        if (saving || before == null) return
        draft = switchedHours(draft, values, before)
        saveFailed = false
        flagged = false
        notice = null
        publish()
    }

    fun discard(): Unit = synchronized(lock) {
        saved?.let { draft = it }
        saveFailed = false
        flagged = false
        publish()
    }

    /** Back with unsaved changes: the bar says "Careful". */
    fun flag(): Unit = synchronized(lock) {
        if (saved != null && draft != saved) {
            flagged = true
            publish()
        }
    }

    /** The bar's Save: sends the draft. Nothing while it is wrong (the bar says so) or on its way. */
    fun save() {
        val sent: NotificationValues
        val before: NotificationValues
        val zone: String?
        synchronized(lock) {
            before = saved ?: return
            zone = savedTimezone
            if (saving || draft == before || !draft.valid) return
            sent = sendable(draft, before)
            draft = sent
            saving = true
            saveFailed = false
            publish()
        }
        scope.launch {
            val ok = try {
                backend.updateNotificationSettings(notificationPatch(sent, before, zone, timezone()))
                true
            } catch (_: CoreException) {
                false
            }
            synchronized(lock) {
                saving = false
                if (ok) {
                    saved = sent
                    flagged = false
                    notice = if (draft == sent) SettingsNotice(SettingsText.NOTIFICATIONS_SAVED, positive = true) else null
                } else {
                    saveFailed = true
                }
                publish()
            }
            // Core's view is current again (and an edit made meanwhile is still the draft). On the
            // collector, after the events core sent with the answer.
            onCollector { read() }
        }
    }

    private fun publish() {
        val current = saved
        state.value = when {
            current != null -> Load.Ready(
                NotificationsForm(
                    values = draft,
                    dirty = draft != current,
                    changes = draft.changesFrom(current),
                    saving = saving,
                    saveFailed = saveFailed,
                    flagged = flagged,
                    notice = notice,
                ),
            )
            failure != null -> Load.Failed(checkNotNull(failure))
            else -> Load.Loading
        }
    }
}

// ----- sessions ------------------------------------------------------------------------------------

/** Core's sign-in methods as Settings > Sessions draws them, in core's words. */
internal fun signInMethodsModel(view: SignInMethodsView, words: SignInWords): SignInMethodsModel = SignInMethodsModel(
    title = words.methodsTitle,
    content = when (val state = view.state) {
        is LoadState.Failed -> Load.Failed(viewErrorText(state.error))
        LoadState.Loading -> Load.Loading
        LoadState.Ready -> Load.Ready(SignInMethodsContent(
            passwordLine = view.passwordLine,
            providerLabel = words.providerLabel,
            providerLine = view.providerLine,
            connected = words.connected.takeIf { view.connected },
            note = view.note,
            changeLabel = words.changeInBrowser,
            changeUrl = view.changeUrl,
        ))
    },
    failed = words.methodsFailed,
)

/**
 * Settings > Sessions: core's list (read when the section is shown, and again after each revoke),
 * and the questions before signing one device out or all the others. A failure stays in its
 * question, for the same button to try again; a success says so above the list.
 */
class SessionsStore(
    private val backend: SettingsBackend,
    private val scope: CoroutineScope,
    private val now: () -> Long = System::currentTimeMillis,
    /** Runs work on [CoreStore]'s collector, after every event core has sent so far (inline without one). */
    private val onCollector: (() -> Unit) -> Unit = { it() },
    /** Encrypted chats' device list; a signed-out session's device comes off it first. */
    private val devices: ListedDevices? = null,
) {
    private val lock = Any()
    private val state = MutableStateFlow(SessionsModel())
    private var confirm: SessionConfirm? = null
    private var notice: SettingsNotice? = null
    private var list: Load<List<SessionItem>> = Load.Loading
    private var signIn: SignInMethodsModel? = null

    @Volatile
    var watched = false
        private set

    val model: StateFlow<SessionsModel> = state

    fun open() {
        watched = true
    }

    /** The section went off screen without being left: a recreation keeps its question and notice. */
    fun hide() {
        watched = false
    }

    fun close(): Unit = synchronized(lock) {
        watched = false
        confirm = null
        notice = null
        publish()
    }

    fun reset(): Unit = synchronized(lock) {
        watched = false
        confirm = null
        notice = null
        list = Load.Loading
        signIn = null
        publish()
    }

    fun read() {
        if (!watched) return
        val view = backend.sessions()
        val methods = backend.signInMethods()
        val rows = view.sessions.map {
            SessionItem(
                id = it.id,
                name = it.deviceName?.takeIf { name -> name.isNotBlank() } ?: "Unknown device",
                detail = sessionDetail(now(), it.lastUsedAtMs, it.ipAddress),
                current = it.isCurrent,
            )
        }
        synchronized(lock) {
            // Hidden while the list was read: another screen's state, not this one's to publish.
            if (!watched) return
            list = loadOf(view.state, rows)
            signIn = methods
            publish()
        }
    }

    /** The sign-out icon of one other device: asks first. */
    fun askRevoke(id: String): Unit = synchronized(lock) {
        if ((confirm?.busy) == true) return
        val session = (list as? Load.Ready)?.value?.firstOrNull { it.id == id && !it.current } ?: return
        confirm = SessionConfirm.One(session.id, session.name)
        publish()
    }

    fun askRevokeOthers(): Unit = synchronized(lock) {
        if ((confirm?.busy) == true) return
        val count = (list as? Load.Ready)?.value.orEmpty().count { !it.current }
        if (count == 0) return
        confirm = SessionConfirm.Others(count)
        publish()
    }

    /** Cancel: nothing while the request is on its way. */
    fun cancel(): Unit = synchronized(lock) {
        if (confirm?.busy == true) return
        confirm = null
        publish()
    }

    fun dismissNotice(): Unit = synchronized(lock) {
        notice = null
        publish()
    }

    /** The dialog's button. */
    fun confirm() {
        val asked: SessionConfirm
        synchronized(lock) {
            asked = confirm ?: return
            if (asked.busy) return
            confirm = when (asked) {
                is SessionConfirm.One -> asked.copy(busy = true, error = null)
                is SessionConfirm.Others -> asked.copy(busy = true, error = null)
            }
            publish()
        }
        scope.launch {
            var ok = true
            val done: SettingsNotice? = try {
                when (asked) {
                    is SessionConfirm.One -> signOut(asked)
                    is SessionConfirm.Others -> signOutOthers(asked.count)
                }
            } catch (_: CoreException) {
                ok = false
                null
            }
            synchronized(lock) {
                if (ok) {
                    confirm = null
                    notice = done
                } else {
                    val message = when (asked) {
                        is SessionConfirm.One -> SettingsText.revokeFailed(asked.device)
                        is SessionConfirm.Others -> SettingsText.OTHERS_FAILED
                    }
                    confirm = when (asked) {
                        is SessionConfirm.One -> asked.copy(busy = false, error = message)
                        is SessionConfirm.Others -> asked.copy(busy = false, error = message)
                    }
                }
                publish()
            }
            onCollector { read() }
        }
    }

    /**
     * A session whose device is on the encrypted chats' list is taken off it first, which ends the
     * session; where the list can't be changed, the session ends all the same and the person hears
     * that the device is still on it. Null: the removal is stored and core ends the session once
     * the server is reached, so nothing is said yet; the device's row shows it is being removed.
     */
    private suspend fun signOut(asked: SessionConfirm.One): SettingsNotice? {
        val done = SettingsNotice(SettingsText.signedOutOf(asked.device), positive = true)
        val keys = devices
        val device = keys?.deviceOf(asked.id)
        if (keys == null || device == null) {
            backend.revokeSession(asked.id)
            return done
        }
        return when (val answer = keys.take(device)) {
            E2eeAnswer.Taken -> null.also { keys.refetchSessions() }
            E2eeAnswer.SessionOnly -> {
                keys.refetchSessions()
                SettingsNotice(keys.signedOutStillListed(asked.device), positive = false)
            }
            // Nothing changed: the entry stays, and its session with it.
            E2eeAnswer.StillMoving -> SettingsNotice(keys.stillMoving(device), positive = false)
            E2eeAnswer.Underway -> SettingsNotice(keys.line(answer).orEmpty(), positive = false)
            else -> {
                backend.revokeSession(asked.id)
                SettingsNotice(keys.signedOutStillListed(asked.device), positive = false)
            }
        }
    }

    /**
     * Every listed device comes off first, then every other session ends. [before] is how many
     * there were: core may have ended some of them before the server is asked to end the rest.
     */
    private suspend fun signOutOthers(before: Int): SettingsNotice {
        val keys = devices
        val others = keys?.others().orEmpty()
        if (keys == null || others.isEmpty()) {
            return SettingsNotice(SettingsText.othersDone(backend.revokeOtherSessions().toInt()), positive = true)
        }
        var listed = false
        try {
            others.forEach { if (keys.take(it) != E2eeAnswer.Taken) listed = true }
            backend.revokeOtherSessions()
        } finally {
            keys.refetchSessions()
        }
        return if (listed) {
            SettingsNotice(keys.someStillListed, positive = false)
        } else {
            SettingsNotice(SettingsText.othersDone(before), positive = true)
        }
    }

    private fun publish() {
        state.value = SessionsModel(list, confirm, notice, signIn)
    }
}

// ----- profile -------------------------------------------------------------------------------------

/** A picture's part of the draft. */
sealed interface PictureChange {
    data object Keep : PictureChange
    data object Remove : PictureChange
    class Replace(val file: PickedFile) : PictureChange
}

/**
 * The text fields that differ from the saved ones, as the request sends them (the web's
 * `textChanges`). [bases] is each edited field's value when it was first edited: a field is sent
 * when the draft differs from that base, not from a profile another device changed meanwhile.
 */
fun textChanges(saved: ProfileDraft, draft: ProfileDraft, bases: Map<ProfileField, String> = emptyMap()): Map<ProfileField, String> =
    buildMap {
        ProfileField.entries.forEach { field ->
            val base = bases[field] ?: saved[field]
            val now = if (field == ProfileField.DisplayName) draft[field].trim() else draft[field]
            if (now != base) put(field, now)
        }
    }

/**
 * Settings > Profile's form, as the web's `useProfileEditor`: your display name, status, "About me",
 * avatar and banner as a draft over the saved profile. Save sends only what changed in one
 * `update_profile` (core uploads a new picture first); a removed picture is [ImageChange.Remove].
 * Reset, or a successful save, drops the draft. Errors show once Save has been pressed.
 */
class ProfileEditStore(
    private val backend: SettingsBackend,
    private val scope: CoroutineScope,
    private val meId: () -> String?,
    /** Runs work on [CoreStore]'s collector, after every event core has sent so far (inline without one). */
    private val onCollector: (() -> Unit) -> Unit = { it() },
    /** A picked avatar decoded for the preview, or null when it won't decode: a test's own. */
    private val previewOf: suspend (PickedFile) -> ImageBitmap? = ::avatarPreviewOf,
) {
    private val lock = Any()
    private val state = MutableStateFlow<Load<ProfileForm>>(Load.Loading)
    /** The saved avatar's file id, for the preview. */
    private var savedAvatarId: String? = null
    /** The picked, unsaved avatar as the preview draws it, once decoded. */
    private var avatarPreview: ImageBitmap? = null
    private var previewJob: Job? = null
    private var username = ""
    private var userId = ""
    private var saved: ProfileDraft? = null
    private var savedAvatar = false
    private var savedBanner = false
    private var edits = ProfileDraft()
    private var editedFields = mutableSetOf<ProfileField>()
    private var bases = mutableMapOf<ProfileField, String>()
    private var avatar: PictureChange = PictureChange.Keep
    private var banner: PictureChange = PictureChange.Keep
    private var showErrors = false
    private var saving = false
    private var uploading: String? = null
    private var saveError: String? = null
    private var avatarProblem: String? = null
    private var bannerProblem: String? = null
    private var flagged = false
    private var notice: SettingsNotice? = null
    private var failure: String? = null

    @Volatile
    var watched = false
        private set

    val form: StateFlow<Load<ProfileForm>> = state

    fun open() {
        watched = true
    }

    /** The section went off screen without being left: a recreation keeps the draft for the return. */
    fun hide() {
        watched = false
    }

    fun close(): Unit = synchronized(lock) {
        watched = false
        clearDraft()
        notice = null
        publish()
    }

    fun reset(): Unit = synchronized(lock) {
        watched = false
        saved = null
        username = ""
        clearDraft()
        saving = false
        notice = null
        failure = null
        state.value = Load.Loading
    }

    private fun clearDraft() {
        edits = saved ?: ProfileDraft()
        editedFields.clear()
        bases.clear()
        avatar = PictureChange.Keep
        banner = PictureChange.Keep
        dropPreview()
        showErrors = false
        saveError = null
        avatarProblem = null
        bannerProblem = null
        flagged = false
    }

    /** Reads core's view of your own profile (on the collector, once the section is shown). */
    fun read() {
        if (!watched) return
        val id = meId() ?: return
        val view = backend.profile(id)
        val edit = backend.profileEdit()
        synchronized(lock) {
            // Hidden while the profile was read: another screen's state, not this one's to publish.
            if (!watched) return
            uploading = edit.upload?.let { "Uploading your ${if (it.image == uniffi.semaphore.ProfileImage.AVATAR) "avatar" else "banner"}…" }
            if (saving) {
                publish()
                return
            }
            val profile = view.profile
            when {
                profile != null -> {
                    val user = profile.user
                    username = user.username
                    userId = user.id
                    val loaded = ProfileDraft(
                        displayName = user.displayName?.takeIf { it.isNotBlank() } ?: user.username,
                        status = profile.status.orEmpty(),
                        bio = profile.bio.orEmpty(),
                    )
                    // A field you are editing keeps its text; the rest follows core.
                    val merged = ProfileField.entries.fold(loaded) { draft, field ->
                        if (field in editedFields) draft.with(field, edits[field]) else draft
                    }
                    saved = loaded
                    edits = merged
                    savedAvatar = user.avatarFileId != null
                    savedAvatarId = user.avatarFileId
                    savedBanner = profile.bannerFileId != null
                    failure = null
                }
                else -> {
                    val load = view.state
                    if (load is LoadState.Failed) {
                        failure = viewErrorText(load.error)
                    } else if (saved == null) {
                        failure = null
                    }
                }
            }
            publish()
        }
    }

    fun change(field: ProfileField, value: String): Unit = synchronized(lock) {
        val current = saved ?: return
        if (saving) return
        saveError = null
        flagged = false
        notice = null
        val base = bases[field] ?: current[field]
        bases[field] = base
        edits = edits.with(field, value)
        if (value == base) {
            editedFields.remove(field)
            bases.remove(field)
        } else {
            editedFields.add(field)
        }
        publish()
    }

    /**
     * Replaces a picture with a picked file. A file the rules refuse changes nothing and is said
     * under its picker; the problem is also returned.
     */
    fun pick(picture: Picture, file: PickedFile): String? = synchronized(lock) {
        if (saving || saved == null) return null
        val problem = PictureRules.problem(file.mimeType, file.sizeBytes)
        if (picture == Picture.Avatar) avatarProblem = problem else bannerProblem = problem
        if (problem == null) {
            saveError = null
            flagged = false
            notice = null
            if (picture == Picture.Avatar) {
                avatar = PictureChange.Replace(file)
                showPreview(file)
            } else {
                banner = PictureChange.Replace(file)
            }
        }
        publish()
        problem
    }

    /** Decodes [file] for the preview off the lock; it lands only while it is still the pick. Under [lock]. */
    private fun showPreview(file: PickedFile) {
        dropPreview()
        previewJob = scope.launch {
            val image = previewOf(file) ?: return@launch
            synchronized(lock) {
                if ((avatar as? PictureChange.Replace)?.file !== file) return@launch
                avatarPreview = image
                publish()
            }
        }
    }

    private fun dropPreview() {
        previewJob?.cancel()
        previewJob = null
        avatarPreview = null
    }

    /** Remove: with no saved picture there is nothing to remove, so dropping a picked one is all it takes. */
    fun remove(picture: Picture): Unit = synchronized(lock) {
        if (saving || saved == null) return
        saveError = null
        flagged = false
        notice = null
        val hasSaved = if (picture == Picture.Avatar) savedAvatar else savedBanner
        val next = if (hasSaved) PictureChange.Remove else PictureChange.Keep
        if (picture == Picture.Avatar) {
            avatar = next
            dropPreview()
            avatarProblem = null
        } else {
            banner = next
            bannerProblem = null
        }
        publish()
    }

    fun discard(): Unit = synchronized(lock) {
        if (saving) return
        clearDraft()
        publish()
    }

    fun flag(): Unit = synchronized(lock) {
        if (saved != null && changeCount() > 0) {
            flagged = true
            publish()
        }
    }

    private fun changeCount(): Int {
        val current = saved ?: return 0
        return textChanges(current, edits, bases).size + (if (avatar is PictureChange.Keep) 0 else 1) + (if (banner is PictureChange.Keep) 0 else 1)
    }

    /** The bar's Save. Nothing while the draft is wrong (the fields say why) or a save is on its way. */
    fun save() {
        val current: ProfileDraft
        val sentAvatar: PictureChange
        val sentBanner: PictureChange
        val changed: Map<ProfileField, String>
        synchronized(lock) {
            current = saved ?: return
            if (saving) return
            showErrors = true
            if (validateProfile(edits).isNotEmpty()) {
                publish()
                return
            }
            saveError = null
            saving = true
            sentAvatar = avatar
            sentBanner = banner
            changed = textChanges(current, edits, bases)
            publish()
        }
        scope.launch {
            val ok = try {
                val patch = ProfilePatch(
                    displayName = changed[ProfileField.DisplayName],
                    bio = changed[ProfileField.Bio],
                    status = changed[ProfileField.Status],
                    avatar = imageChange(sentAvatar),
                    banner = imageChange(sentBanner),
                )
                backend.updateProfile(patch)
                true
            } catch (_: CoreException) {
                false
            } catch (_: UnreadableFile) {
                synchronized(lock) { saveError = "Couldn't read that picture. Pick it again." }
                false
            }
            synchronized(lock) {
                saving = false
                uploading = null
                if (ok) {
                    clearDraft()
                    notice = SettingsNotice(SettingsText.PROFILE_SAVED, positive = true)
                } else if (saveError == null) {
                    saveError = SettingsText.PROFILE_SAVE_FAILED
                }
                publish()
            }
            onCollector { read() }
        }
    }

    /** A picked picture's bytes are read only now (off the main thread); a removal needs none. */
    private suspend fun imageChange(change: PictureChange): ImageChange? = when (change) {
        PictureChange.Keep -> null
        PictureChange.Remove -> ImageChange.Remove
        is PictureChange.Replace -> {
            val bytes = withContext(Dispatchers.IO) { change.file.read() }
            ImageChange.Set(DraftFile(change.file.name, change.file.mimeType, bytes))
        }
    }

    private fun publish() {
        val current = saved
        state.value = when {
            current != null -> {
                val errors = if (showErrors) validateProfile(edits) else emptyMap()
                val changes = changeCount()
                Load.Ready(
                    ProfileForm(
                        id = userId,
                        username = username,
                        draft = edits,
                        errors = errors,
                        avatar = pictureState(avatar, savedAvatar),
                        avatarFileId = savedAvatarId,
                        pickedAvatar = avatarPreview.takeIf { avatar is PictureChange.Replace },
                        banner = pictureState(banner, savedBanner),
                        dirty = changes > 0,
                        changes = changes,
                        saving = saving,
                        uploading = if (saving) uploading else null,
                        saveError = saveError,
                        avatarProblem = avatarProblem,
                        bannerProblem = bannerProblem,
                        flagged = flagged,
                        notice = notice,
                    ),
                )
            }
            failure != null -> Load.Failed(checkNotNull(failure))
            else -> Load.Loading
        }
    }

    private fun pictureState(change: PictureChange, hasSaved: Boolean) = when (change) {
        PictureChange.Keep -> PictureState(PictureKind.Keep, hasSaved)
        PictureChange.Remove -> PictureState(PictureKind.Remove, hasSaved)
        is PictureChange.Replace -> PictureState(PictureKind.Replace, hasSaved, change.file.name)
    }
}

/**
 * A picked avatar for the profile preview: decoded off the main thread to about twice the
 * preview's size and cropped square by the avatar; null when it can't be read or decoded (the
 * preview keeps the initials, and Save still says what's wrong).
 */
suspend fun avatarPreviewOf(file: PickedFile): ImageBitmap? = withContext(Dispatchers.IO) {
    try {
        val bytes = file.read()
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        if (!imageDecodable(bytes.size, bounds.outWidth, bounds.outHeight, bounds.outMimeType)) return@withContext null
        val shorter = minOf(bounds.outWidth, bounds.outHeight)
        val options = BitmapFactory.Options().apply { inSampleSize = sampleSize(shorter, shorter, PREVIEW_SIDE) }
        val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: return@withContext null
        coverScaled(bitmap, PREVIEW_SIDE).asImageBitmap()
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Throwable) {
        null
    }
}

/** The preview's avatar is `avatar.lg`: 44 dp, under 200 px on any phone. */
private const val PREVIEW_SIDE = 192

// ----- appearance ----------------------------------------------------------------------------------

fun Rgb.toHex(): String = "#%02x%02x%02x".format(r.toInt(), g.toInt(), b.toInt())

/** `#rrggbb` as the core's colour, or null for anything else. */
fun parseRgb(hex: String): Rgb? {
    val text = hex.trim()
    if (!Regex("#[0-9a-fA-F]{6}").matches(text)) return null
    val value = text.drop(1).toInt(16)
    return Rgb(((value shr 16) and 0xFF).toUByte(), ((value shr 8) and 0xFF).toUByte(), (value and 0xFF).toUByte())
}

/**
 * The appearance as the section shows it: the mode in effect (the system's while it is followed),
 * and with themes the two grids, [chosen]'s on top (the one in use while none was chosen).
 */
fun appearanceModel(view: AppearanceView, systemDark: Boolean, chosen: ModeChoice? = null): AppearanceModel {
    val appearance = view.appearance
    val shown = modeChoice(appearance.resolvedMode(systemDark))
    val top = chosen?.takeUnless { appearance.matchSystem } ?: shown
    return AppearanceModel(
        mode = shown,
        matchSystem = appearance.matchSystem,
        colourHex = appearance.base.toHex(),
        intensity = when (appearance.intensity) {
            uniffi.semaphore.ThemeIntensity.MINIMAL -> IntensityChoice.Minimal
            uniffi.semaphore.ThemeIntensity.BALANCED -> IntensityChoice.Balanced
            uniffi.semaphore.ThemeIntensity.VIBRANT -> IntensityChoice.Vibrant
        },
        load = when (view.state) {
            is LoadState.Ready -> AppearanceLoad.Ready
            is LoadState.Failed -> AppearanceLoad.Failed
            else -> AppearanceLoad.Loading
        },
        saveFailed = view.saveFailed,
        themes = appearance.themes?.let { themesModel(appearance, top) },
    )
}

private fun modeChoice(mode: ThemeMode): ModeChoice = if (mode == ThemeMode.DARK) ModeChoice.Dark else ModeChoice.Light

private fun ModeChoice.core(): ThemeMode = if (this == ModeChoice.Dark) ThemeMode.DARK else ThemeMode.LIGHT

private fun themesModel(appearance: Appearance, top: ModeChoice): ThemesModel = ThemesModel(
    grids = listOf(top, ModeChoice.entries.first { it != top }).map { mode ->
        val grid = themeGrid(appearance, mode.core())
        ThemeGridModel(
            mode = mode,
            tiles = grid.tiles.map { tile ->
                ThemeOption(tile.key, tile.name, tile.line, tile.palette.toKitPalette(mode == ModeChoice.Dark))
            },
            selected = grid.selected,
            canStart = grid.start != null,
            copyNote = grid.copyNote,
            custom = grid.custom?.let { controls ->
                ThemeCustomModel(
                    background = controls.look.base.toHex(),
                    accent = controls.look.accent.toHex(),
                    strength = controls.look.tintHundredths.toString(),
                    shade = controls.look.shade,
                    shades = shadeChoices(mode.core()).map { SelectOption(it.value, it.label) },
                    stored = controls.stored,
                    accentNote = controls.accentNote,
                )
            },
        )
    },
    strengths = strengthChoices().map { RadioOption(it.value, it.label) },
)

/**
 * Settings > Appearance writes, each applied at once: core shows a change before the server has
 * it, [CoreStore.appearance] follows, and so does the theme. There is no draft and no bar (the
 * web's section, and Discord's).
 */
class AppearanceSettings(private val backend: SettingsBackend, private val scope: CoroutineScope) {
    private fun send(patch: AppearancePatch) = write { backend.updateAppearance(patch) }

    private fun write(change: suspend () -> Unit) {
        scope.launch {
            try {
                change()
            } catch (_: CoreException) {
                // Core says the save failed, and the section offers to try again.
            }
        }
    }

    private fun patch(
        mode: ThemeMode? = null,
        intensity: uniffi.semaphore.ThemeIntensity? = null,
        base: Rgb? = null,
        matchSystem: Boolean? = null,
    ) = AppearancePatch(mode = mode, accent = null, intensity = intensity, base = base, matchSystem = matchSystem, loadRemoteContent = null)

    fun setMode(mode: ModeChoice) = send(patch(mode = mode.core()))

    fun setMatchSystem(on: Boolean) = send(patch(matchSystem = on))

    /** A colour as `#rrggbb`; anything else is ignored (the field only sends a whole colour). */
    fun setColour(hex: String) {
        parseRgb(hex)?.let { send(patch(base = it)) }
    }

    fun setIntensity(intensity: IntensityChoice) = send(
        patch(
            intensity = when (intensity) {
                IntensityChoice.Minimal -> uniffi.semaphore.ThemeIntensity.MINIMAL
                IntensityChoice.Balanced -> uniffi.semaphore.ThemeIntensity.BALANCED
                IntensityChoice.Vibrant -> uniffi.semaphore.ThemeIntensity.VIBRANT
            },
        ),
    )

    /** A tile of [mode]'s grid. */
    fun pickTheme(mode: ModeChoice, key: String) = send(themePickPatch(backend.appearance().appearance, mode.core(), key))

    /** "Start from this theme": the marked theme of [mode] becomes its custom look. */
    fun startFromTheme(mode: ModeChoice) {
        val look = themeGrid(backend.appearance().appearance, mode.core()).start ?: return
        send(customLookPatch(mode.core(), look))
    }

    /** One control of [mode]'s custom look; what isn't a colour or a number is ignored. */
    fun changeCustom(mode: ModeChoice, change: CustomChange) {
        val look = themeGrid(backend.appearance().appearance, mode.core()).custom?.look ?: return
        val next = when (change) {
            is CustomChange.Background -> look.copy(base = parseRgb(change.hex) ?: return)
            is CustomChange.Accent -> look.copy(accent = parseRgb(change.hex) ?: return)
            is CustomChange.Strength -> look.copy(tintHundredths = change.value.toUShortOrNull() ?: return)
            is CustomChange.Shade -> look.copy(shade = change.value)
        }
        if (next != look) send(customLookPatch(mode.core(), next))
    }

    fun resetCustom(mode: ModeChoice) = send(customLookPatch(mode.core(), null))

    fun retrySave() = write { backend.retryAppearanceSave() }

    fun retryRead() = backend.retryAppearanceRead()
}

// ----- sign out ------------------------------------------------------------------------------------

/**
 * Signing out, behind its confirm: [ask] opens the dialog, [confirm] signs out. [onSigningOut] runs
 * just before core is asked (so the screens know the session that ends is a deliberate sign-out,
 * not a refusal), and [onFailed] if core could not. On success core's session ends and the app
 * goes to sign-in by itself.
 */
class SignOutStore(
    private val backend: SettingsBackend,
    private val scope: CoroutineScope,
    private val onSigningOut: () -> Unit = {},
    private val onFailed: () -> Unit = {},
    /** Null, or nothing to ask about: encrypted chats are off, and signing out is done at once. */
    private val keys: SignOutKeys? = null,
    /** A look, taken while signed in, at whether that account's keys are still on this device. */
    private val keysLook: () -> (() -> Boolean) = { { false } },
) {
    private val state = MutableStateFlow<SignOutPhase>(SignOutPhase.Idle)

    val phase: StateFlow<SignOutPhase> = state

    /**
     * Core is at work on this device's keys because the person is signing out: a session that
     * ends meanwhile may be that (the server ends the session of a device taken off the list).
     * Where the session is over, [sessionEnded] clears it, not what core answered.
     */
    @Volatile
    var underWay = false
        private set

    /** What is sent to hear how far a deletion is; "Try again" sends delete. */
    @Volatile
    private var deletion = E2eeSignOut.ASK
    private var offer: Job? = null

    /** How many sessions have ended. */
    private val ends = AtomicInteger()

    /** A sign-out that core has a say in: its session, and the look at that account's keys. */
    private inner class Leaving(val keys: SignOutKeys) {
        private val of = ends.get()
        val kept = keysLook()

        /** Its session has ended, also where another one has begun since. */
        fun over() = ends.get() != of || keys.over()

        /** What to say of keys that were to be deleted and may not be. */
        fun stillHere() = if (kept()) keys.notDeleted() else null
    }

    @Volatile
    private var leaving: Leaving? = null

    private fun busy(phase: SignOutPhase) = phase is SignOutPhase.Working || phase is SignOutPhase.Deleting ||
        (phase as? SignOutPhase.Keys)?.busy != null

    fun ask() = state.compareAndSetLoop { if (busy(it) || it is SignOutPhase.Keys) it else SignOutPhase.Confirming }

    fun cancel() = state.compareAndSetLoop { if (busy(it)) it else SignOutPhase.Idle }

    /**
     * The session is over. A question with nothing chosen goes, there being nothing to ask, and
     * nothing more is sent to core for a sign-out of it.
     */
    fun sessionEnded() {
        ends.incrementAndGet()
        underWay = false
        state.compareAndSetLoop { if (it is SignOutPhase.Keys && it.busy == null) SignOutPhase.Idle else it }
    }

    /** A new session: nothing of a sign-out before it is under way. */
    fun signedIn() {
        underWay = false
    }

    fun confirm() {
        val before = state.value
        if (before != SignOutPhase.Confirming && before !is SignOutPhase.Failed && before != SignOutPhase.Idle) return
        if (!state.compareAndSet(before, SignOutPhase.Working)) return
        scope.launch {
            val keys = keys
            if (keys == null || !keys.asks()) {
                signOut(then = SignOutPhase.Idle)
            } else {
                underWay = true
                val now = Leaving(keys).also { leaving = it }
                answered(now, E2eeSignOut.ASK, keys.signOut(E2eeSignOut.ASK), asked = null)
            }
        }
    }

    /** Keep or delete, on core's question. */
    fun choose(choice: SignOutChoice) {
        val now = leaving ?: return
        val asked = state.value as? SignOutPhase.Keys ?: return
        if (asked.busy != null) return
        val chosen = asked.copy(busy = choice, line = null)
        if (!state.compareAndSet(asked, chosen)) return
        underWay = true
        val sent = if (choice == SignOutChoice.Keep) E2eeSignOut.KEEP else E2eeSignOut.DELETE
        scope.launch { answered(now, sent, now.keys.signOut(sent), chosen) }
    }

    /** "Try again" while the keys are deleted: core takes it up where it stopped. */
    fun tryAgain() {
        val keys = keys ?: return
        val before = state.value
        if ((before as? SignOutPhase.Deleting)?.tryAgain == null) return
        // The wait may end meanwhile: then the progress must not come back.
        if (!state.compareAndSet(before, keys.deleting(tryAgain = false))) return
        deletion = E2eeSignOut.DELETE
        offerLater(keys)
    }

    /** What core answered: on with the sign-out, or the person is asked. */
    private suspend fun answered(now: Leaving, sent: E2eeSignOut, answer: E2eeAnswer, asked: SignOutPhase.Keys?) {
        val keys = now.keys
        val over = now.over()
        when {
            answer == E2eeAnswer.Taken -> leave(now, said = null)
            answer == E2eeAnswer.KeptKeys -> leave(now, said = keys.kept())
            // Core goes on by itself while the session lasts.
            answer == E2eeAnswer.Underway && sent != E2eeSignOut.KEEP ->
                if (over) leave(now, said = now.stillHere()) else awaitDeletion(now, sent)
            // Nothing was changed, and the session is over: it is said what became of the keys.
            over -> leave(now, said = if (sent == E2eeSignOut.DELETE) keys.notDeleted() else keys.kept())
            else -> {
                state.value = if (asked == null) keys.question(answer) else keys.failed(asked, sent)
                underWay = false
            }
        }
    }

    /** Nothing can be chosen anymore: ask core until it is done. */
    private suspend fun awaitDeletion(now: Leaving, sent: E2eeSignOut) {
        val keys = now.keys
        deletion = sent
        state.value = keys.deleting(tryAgain = false)
        offerLater(keys)
        var done = false
        var said: SignOutPhase.Said? = null
        while (!done) {
            delay(DELETING_POLL_MS)
            // A session that ended takes no tap, and with encrypted chats off none finishes this.
            if (now.over() || !keys.asks()) break
            val answer = keys.signOut(deletion)
            if (answer == E2eeAnswer.KeptKeys) said = keys.kept()
            done = answer == E2eeAnswer.Taken || answer == E2eeAnswer.KeptKeys
        }
        offer?.cancel()
        leave(now, if (done) said else now.stillHere())
    }

    private fun offerLater(keys: SignOutKeys) {
        offer?.cancel()
        offer = scope.launch {
            delay(DELETING_RETRY_MS)
            state.compareAndSetLoop { if (it is SignOutPhase.Deleting) keys.deleting(tryAgain = true) else it }
        }
    }

    /** Nothing is left to ask; [said] is what became of the keys, where that is news. */
    private suspend fun leave(now: Leaving, said: SignOutPhase.Said?) {
        val then = said ?: SignOutPhase.Idle
        if (now.over()) {
            // [underWay] stays until the app has heard of the end ([sessionEnded]).
            state.value = then
        } else {
            state.value = SignOutPhase.Working
            signOut(then)
            underWay = false
        }
    }

    private suspend fun signOut(then: SignOutPhase) {
        onSigningOut()
        try {
            backend.signOut()
        } catch (_: CoreException) {
            onFailed()
            state.value = SignOutPhase.Failed(SettingsText.SIGN_OUT_FAILED)
            return
        }
        state.value = then
    }

    private companion object {
        /** How often a deletion that is not done yet is asked about. */
        const val DELETING_POLL_MS = 2_000L

        /** When "Try again" is offered for one. */
        const val DELETING_RETRY_MS = 30_000L
    }

    private inline fun MutableStateFlow<SignOutPhase>.compareAndSetLoop(next: (SignOutPhase) -> SignOutPhase) {
        while (true) {
            val before = value
            if (compareAndSet(before, next(before))) return
        }
    }
}

// ----- the whole ------------------------------------------------------------------------------------

/**
 * Settings > Privacy's "Keep my voice out of replays". Core owns the state (what is saved, what
 * is on its way, what went wrong); this reads it again on each change and passes presses on.
 */
class ReplayVoiceStore(private val backend: SettingsBackend, private val scope: CoroutineScope) {
    private val lock = Any()
    private val state = MutableStateFlow<ReplayVoiceModel?>(null)

    @Volatile
    var watched = false
        private set

    val model: StateFlow<ReplayVoiceModel?> = state

    fun open() {
        watched = true
        backend.refreshReplayVoice()
    }

    fun read() = synchronized(lock) { state.value = backend.replayVoice() }

    fun set(on: Boolean) {
        // Undispatched: two quick presses reach core in the order they were made.
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                backend.setKeepVoiceOut(on)
            } catch (_: CoreException) {
                // Core puts the switch back and says it wasn't saved.
            }
            read()
        }
        read()
    }

    fun close() = synchronized(lock) {
        watched = false
        state.value = null
    }
}

/**
 * The settings' stores. A section is read only while it is shown ([open] .. [hide] or [close]):
 * reading core's sessions or notification settings fetches them. [refresh] runs on [CoreStore]'s
 * collector after each burst, with the views it changed (or all of them on a refresh), and reads
 * only the sections shown whose view changed.
 */
class SettingsStore(
    backend: SettingsBackend,
    scope: CoroutineScope,
    meId: () -> String?,
    timezone: () -> String,
    now: () -> Long = System::currentTimeMillis,
    /** Asks the collector for a read (a section was opened). */
    private val onOpened: () -> Unit = {},
    /** Runs work on [CoreStore]'s collector, after every event core has sent so far (inline without one). */
    onCollector: (() -> Unit) -> Unit = { it() },
    private val e2ee: E2eeStore? = null,
) {
    val notifications = NotificationsStore(backend, scope, timezone, onCollector)
    val sessions = SessionsStore(backend, scope, now, onCollector, e2ee)
    val profile = ProfileEditStore(backend, scope, meId, onCollector)
    val appearance = AppearanceSettings(backend, scope)
    val replayVoice = ReplayVoiceStore(backend, scope)

    private val meIdProvider = meId

    fun open(section: SettingsSection) {
        when (section) {
            SettingsSection.Notifications -> notifications.open()
            SettingsSection.Sessions -> sessions.open()
            SettingsSection.Profile -> profile.open()
            SettingsSection.Privacy -> replayVoice.open()
            SettingsSection.Appearance, SettingsSection.Voice, SettingsSection.Updates, SettingsSection.About -> Unit
        }
        onOpened()
    }

    /** The section is still the route but off screen (a recreation): its draft stays for the return. */
    fun hide(section: SettingsSection, recreating: Boolean = false) {
        when (section) {
            SettingsSection.Notifications -> notifications.hide()
            SettingsSection.Sessions -> {
                sessions.hide()
                e2ee?.hide(recreating)
            }
            SettingsSection.Profile -> profile.hide()
            SettingsSection.Appearance, SettingsSection.Voice, SettingsSection.Privacy, SettingsSection.Updates, SettingsSection.About -> Unit
        }
    }

    /** The section's route was popped: leaving it drops its draft. */
    fun close(section: SettingsSection) {
        when (section) {
            SettingsSection.Notifications -> notifications.close()
            SettingsSection.Sessions -> {
                sessions.close()
                e2ee?.leave()
            }
            SettingsSection.Profile -> profile.close()
            SettingsSection.Privacy -> replayVoice.close()
            SettingsSection.Appearance, SettingsSection.Voice, SettingsSection.Updates, SettingsSection.About -> Unit
        }
    }

    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        if (notifications.watched && (requested || ViewKey.NotificationSettings in views)) notifications.read()
        if (sessions.watched && (requested || ViewKey.Sessions in views)) sessions.read()
        if (replayVoice.watched && (requested || ViewKey.Appearance in views)) replayVoice.read()
        if (profile.watched) {
            val me = meIdProvider()
            if (requested || ViewKey.ProfileEdit in views || views.any { it is ViewKey.Profile && it.userId == me }) profile.read()
        }
    }

    /** The session ended: nothing of it is kept. */
    fun reset() {
        notifications.reset()
        sessions.reset()
        profile.reset()
        replayVoice.close()
    }
}
