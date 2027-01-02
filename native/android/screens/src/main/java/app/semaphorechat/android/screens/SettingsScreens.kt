// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.key
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.ColourField
import app.semaphorechat.android.kit.ColourSwatch
import app.semaphorechat.android.kit.PillTone
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.IslandFrame
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.RadioGroup
import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.kit.SelectField
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Slider
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.Switch
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.ThemeGrid
import app.semaphorechat.android.kit.voice.GridBucket
import app.semaphorechat.android.kit.voice.VideoTile
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.layout.LocalDetailBeside
import app.semaphorechat.android.kit.layout.LocalInPane
import app.semaphorechat.android.kit.personColour

/** Test tags of the settings' controls, for the device test. */
object SettingsTags {
    const val LIST = "settings-list"
    const val SIGN_OUT_ROW = "settings-sign-out"
    const val SAVE = "settings-save"
    const val RESET = "settings-reset"
    const val UPDATE_AUTOMATIC = "settings-update-automatic"
    const val UPDATE_CHECK_NOW = "settings-update-check-now"
    const val VERSION = "settings-version"
    const val ABOUT_SOURCE = "settings-about-source"
    const val ABOUT_LICENCES = "settings-about-licences"
    const val ABOUT_DEBUG_LOGGING = "settings-about-debug-logging"
    const val ABOUT_EXPORT_LOGS = "settings-about-export-logs"
    const val LICENCES_TEXT = "settings-licences-text"
    const val INSTANCE_ADMIN_ROW = "settings-instance-admin"
}

/** What leaving the open settings frame (a tap in its list) does. */
sealed interface LeaveVerdict {
    /** No page of the frame holds unsaved changes. */
    data object Go : LeaveVerdict

    /** The page on top holds them: flag it and stay. */
    data object Stay : LeaveVerdict

    /** A page under the top holds them: pop back to [to], flag it and stay. */
    data class Back(val to: Route) : LeaveVerdict
}

/**
 * The rule behind [SettingsGuard]: the pages of the frame [stack] shows (those over its list), top
 * first; the first one in [dirty] decides. A clean page never blocks.
 */
fun leaveVerdict(stack: List<Route>, dirty: Map<Route, Boolean>): LeaveVerdict {
    val list = (frameOf(stack) as? Frame.SettingsPages)?.list ?: return LeaveVerdict.Go
    val pages = stack.filter { it != list && (frameOf(listOf(it)) as? Frame.SettingsPages)?.list == list }
    val first = pages.asReversed().firstOrNull { dirty[it] == true } ?: return LeaveVerdict.Go
    return if (first == stack.last()) LeaveVerdict.Stay else LeaveVerdict.Back(first)
}

/**
 * What the open pages of a settings frame tell the list beside them (Compact and Wide): whether
 * they hold unsaved changes. Tapping another section while one does asks the page first, the same
 * unsaved-changes question the system Back raises, so nothing typed is lost silently. A page that
 * something was pushed over (push setup over Notifications, Members over a role) leaves the
 * composition but its route stays on [stack], so it keeps its last state; one whose route is gone
 * is forgotten. [back] pops the stack to a route.
 */
class SettingsGuard(
    private val stack: () -> List<Route>,
    private val back: (Route) -> Unit,
) {
    private class Entry(var read: (() -> Pair<Boolean, () -> Unit>)?, var dirty: Boolean, var flag: () -> Unit)

    private val entries = mutableMapOf<Route, Entry>()

    internal fun register(route: Route, read: () -> Pair<Boolean, () -> Unit>): () -> Unit {
        val entry = Entry(read, false, {})
        entries[route] = entry
        return {
            if (entries[route] === entry) {
                if (route in stack()) {
                    val (dirty, flag) = read()
                    entry.read = null
                    entry.dirty = dirty
                    entry.flag = flag
                } else {
                    entries.remove(route)
                }
            }
        }
    }

    private fun Entry.state(): Pair<Boolean, () -> Unit> = read?.invoke() ?: (dirty to flag)

    /** `true` when a page of the frame has unsaved changes: it has flagged them, and the caller must stay. */
    fun blocked(): Boolean {
        val now = stack()
        val states = entries.filterKeys { it in now }.mapValues { it.value.state() }
        return when (val verdict = leaveVerdict(now, states.mapValues { it.value.first })) {
            LeaveVerdict.Go -> false
            LeaveVerdict.Stay -> {
                states.getValue(now.last()).second()
                true
            }
            is LeaveVerdict.Back -> {
                states.getValue(verdict.to).second()
                back(verdict.to)
                true
            }
        }
    }
}

/** The route of the page being drawn in the content pane, for its frame to register under. */
val LocalSettingsRoute = compositionLocalOf<Route?> { null }

/** Provided to the content pane only, so the list's own frame never registers as the open page. */
val LocalSettingsGuard = compositionLocalOf<SettingsGuard?> { null }

/** The page being drawn is a first-level section with its list beside it: it hides its Back arrow. */
val LocalFirstLevelBeside = compositionLocalOf { false }

/**
 * A settings screen's frame: an island with a Back header (the web's phone settings template:
 * Back, then the section's name), the scrolling [content], and the unsaved-changes [bar] under
 * it when a section has one. With [dirty] the system Back and the header's Back flag the bar
 * ([onFlag]) and stay, as the web does (it never drops a draft silently). In a settings layout's
 * pane the pane is the island, and a first-level section has no Back arrow: its list is beside it.
 */
@Composable
internal fun SettingsFrame(
    title: String,
    onBack: () -> Unit,
    dirty: Boolean = false,
    onFlag: () -> Unit = {},
    /** False where Back keeps the unsaved changes (a page over the one that owns them). */
    holdBack: Boolean = true,
    bar: (@Composable () -> Unit)? = null,
    content: @Composable () -> Unit,
) {
    BackHandler(enabled = dirty && holdBack, onBack = onFlag)
    val guard = LocalSettingsGuard.current
    val route = LocalSettingsRoute.current
    val latest by rememberUpdatedState(dirty to onFlag)
    DisposableEffect(guard, route) {
        val unregister = if (route != null) guard?.register(route) { latest } else null
        onDispose { unregister?.invoke() }
    }
    val showBack = !(LocalFirstLevelBeside.current && LocalDetailBeside.current)
    val inPane = LocalInPane.current
    // One call site for everything: a width change only moves modifiers, padding and the frame, so the
    // section keeps its scroll position and what it holds.
    val inset = if (LocalDetailBeside.current) Tokens.Space.Md else Tokens.Space.None
    Column(
        // In a pane the pane is the island (the nav pane's pads itself, the content pane's has none).
        modifier = if (inPane) Modifier.fillMaxSize().padding(inset) else Modifier.fillMaxSize().safeDrawingPadding().padding(Tokens.Space.Sm),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        IslandFrame(
            framed = !inPane,
            modifier = Modifier.weight(1f),
            padding = if (inPane) SurfacePadding.None else SurfacePadding.Md,
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                if (showBack) IconButton(Icons.ArrowLeft, label = SettingsText.BACK, onClick = if (dirty && holdBack) onFlag else onBack)
                Box(Modifier.weight(1f)) { Text(title, variant = TextVariant.Title, heading = true, truncate = true) }
            }
            Column(
                modifier = Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(top = Tokens.Space.Sm),
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg),
            ) { content() }
        }
        bar?.invoke()
    }
}

/** A titled group of settings in a section ("Desktop", "Sounds"). */
@Composable
internal fun SettingsGroup(title: String, content: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        Text(title, variant = TextVariant.Name, heading = true)
        content()
    }
}

/** A section while its settings load: placeholder rows, announced by [label]. */
@Composable
internal fun SectionSkeleton(label: String, rows: Int = 4) {
    Column(
        modifier = Modifier.semantics { contentDescription = label },
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
    ) { repeat(rows) { Skeleton(SkeletonShape.TextLines(2)) } }
}

/** The unsaved-changes bar (the web's `useSettingsFooter`): what is unsaved, Reset and Save ([saveLabel]: "Create role" on a new one). */
@Composable
internal fun UnsavedBar(
    text: String,
    danger: Boolean,
    saving: Boolean,
    onReset: () -> Unit,
    onSave: () -> Unit,
    saveLabel: String = SettingsText.SAVE,
    canSave: Boolean = true,
) {
    Card(modifier = Modifier.testTag("settings-unsaved-bar")) {
        Text(text, tone = if (danger) TextTone.Danger else TextTone.Secondary)
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), modifier = Modifier.fillMaxWidth()) {
            Button(SettingsText.RESET, onClick = onReset, variant = ButtonVariant.Ghost, enabled = !saving, modifier = Modifier.weight(1f).testTag(SettingsTags.RESET))
            Button(saveLabel, onClick = onSave, variant = ButtonVariant.Primary, enabled = canSave, loading = saving, modifier = Modifier.weight(1f).testTag(SettingsTags.SAVE))
        }
    }
}

// ----- the list ------------------------------------------------------------------------------------

/**
 * Settings on a phone: Back, the account, then a row per section and Sign out… at the foot (the
 * web's phone Lounge has Settings, Your profile and Sign out… in its "All communities" sheet;
 * Discord's list ends with Log Out), the version under them. [version] comes from the app module
 * (BuildConfig's VERSION_NAME); null hides it.
 */
@Composable
fun SettingsListScreen(
    account: SettingsAccount?,
    onBack: () -> Unit,
    onOpen: (SettingsSection) -> Unit,
    onSignOut: () -> Unit,
    version: String? = null,
    /** The user holds any instance admin action: Settings offers the instance admin (#1191). */
    instanceAdmin: Boolean = false,
    onInstanceAdmin: () -> Unit = {},
    /** The section open beside the list (Compact and Wide): its row is the selected one. */
    selected: SettingsSection? = null,
    /** A press on the account card: your own profile. */
    onOpenProfile: (() -> Unit)? = null,
) {
    SettingsFrame(SettingsText.TITLE, onBack) {
        if (account != null) {
            Card(onClick = onOpenProfile) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                    Avatar(account.name, colour = personColour(account.id), size = AvatarSize.Lg, decorative = true, picture = account.avatarFileId)
                    Column(Modifier.weight(1f)) {
                        Text(account.name, variant = TextVariant.Name, truncate = true)
                        Text("@${account.username}", variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
                        account.status?.takeIf { it.isNotBlank() }?.let { Text(it, variant = TextVariant.Meta, truncate = true) }
                    }
                }
            }
        }
        Column(Modifier.testTag(SettingsTags.LIST), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            SettingsSection.entries.forEach { section ->
                ListRow(
                    section.title,
                    size = app.semaphorechat.android.kit.ListRowSize.Lg,
                    leading = { Icon(section.icon(), size = IconSize.Md) },
                    chevron = true,
                    selected = section == selected,
                    onClick = { onOpen(section) },
                    modifier = Modifier.testTag("settings-row-${section.name}"),
                )
            }
        }
        if (instanceAdmin) {
            ListRow(
                InstanceAdminText.ADMIN_ENTRY,
                size = app.semaphorechat.android.kit.ListRowSize.Lg,
                leading = { Icon(Icons.ShieldUser, size = IconSize.Md) },
                chevron = true,
                onClick = onInstanceAdmin,
                modifier = Modifier.testTag(SettingsTags.INSTANCE_ADMIN_ROW),
            )
        }
        ListRow(
            SettingsText.SIGN_OUT_ROW,
            size = app.semaphorechat.android.kit.ListRowSize.Lg,
            leading = { Icon(Icons.LogOut, size = IconSize.Md, colour = Kit.palette.danger) },
            onClick = onSignOut,
            modifier = Modifier.testTag(SettingsTags.SIGN_OUT_ROW),
        )
        if (version != null) {
            Text(
                AboutText.version(version),
                variant = TextVariant.Small,
                tone = TextTone.Secondary,
                modifier = Modifier.testTag(SettingsTags.VERSION),
            )
        }
    }
}

// ----- updates ---------------------------------------------------------------------------------

/**
 * Settings > Updates: the automatic switch (on by default), "Check now", and what the last
 * answer was. A failure is a warning with Try again, never a blocking dialog. The Android
 * "install unknown apps" grant is asked for only when an update is ready.
 */
@Composable
fun UpdatesScreen(
    model: UpdateSettingsModel,
    actions: UpdateSettingsActions,
    words: DeviceWords,
    onBack: () -> Unit,
) {
    SettingsFrame(SettingsSection.Updates.title, onBack) {
        SettingsGroup(UpdateText.TITLE) {
            Switch(
                checked = model.automatic,
                onCheckedChange = actions.onAutomatic,
                label = words.automaticUpdateChecks,
                description = UpdateText.AUTOMATIC_DESCRIPTION,
                modifier = Modifier.testTag(SettingsTags.UPDATE_AUTOMATIC),
            )
            ListRow(
                UpdateText.CHECK_NOW,
                leading = { Icon(Icons.RefreshCw, size = IconSize.Md) },
                onClick = actions.onCheckNow,
                modifier = Modifier.testTag(SettingsTags.UPDATE_CHECK_NOW),
            )
        }
        when (val state = model.state) {
            UpdateState.Idle -> Text(words.updateNotChecked, variant = TextVariant.Meta, tone = TextTone.Secondary)
            UpdateState.Checking -> Text(UpdateText.CHECKING, variant = TextVariant.Meta, tone = TextTone.Secondary)
            UpdateState.UpToDate -> Text(UpdateText.UP_TO_DATE, variant = TextVariant.Meta, tone = TextTone.Secondary)
            is UpdateState.Available -> {
                Text(UpdateText.available(state.update.version), variant = TextVariant.BodyStrong)
                Button(
                    UpdateText.UPDATE,
                    onClick = { actions.onInstall(state.update) },
                    variant = ButtonVariant.Primary,
                    fullWidth = true,
                )
            }
            is UpdateState.Downloading -> Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                Text(UpdateText.downloading(state.received, state.total), variant = TextVariant.Meta, tone = TextTone.Secondary)
                UpdateProgressBar(if (state.total > 0) state.received.toFloat() / state.total else 0f)
            }
            is UpdateState.Verifying -> Text(UpdateText.VERIFYING, variant = TextVariant.Meta, tone = TextTone.Secondary)
            is UpdateState.Installing -> Text(UpdateText.INSTALLING, variant = TextVariant.Meta, tone = TextTone.Secondary)
            is UpdateState.NeedsPermission -> Alert(
                AlertSeverity.Warning,
                UpdateText.INSTALL_PERMISSION,
                action = AlertAction(UpdateText.OPEN_SETTINGS, actions.onOpenSettings),
            )
            is UpdateState.Failed -> Alert(
                AlertSeverity.Danger,
                state.message,
                title = UpdateText.FAILED,
                action = AlertAction(UpdateText.RETRY, actions.onRetry),
            )
        }
    }
}

/** A thin determinate bar for the update download (the same look as an attachment upload's). */
@Composable
internal fun UpdateProgressBar(fraction: Float) {
    val palette = Kit.palette
    Box(
        Modifier.fillMaxWidth().height(Tokens.Space.Xs).clip(CircleShape).background(palette.hairline)
            .clearAndSetSemantics {},
    ) {
        Box(Modifier.fillMaxHeight().fillMaxWidth(fraction.coerceIn(0f, 1f)).background(palette.accent))
    }
}

private fun SettingsSection.icon() = when (this) {
    SettingsSection.Profile -> Icons.User
    SettingsSection.Notifications -> Icons.Bell
    SettingsSection.Voice -> Icons.Mic
    SettingsSection.Appearance -> Icons.Eye
    SettingsSection.Privacy -> Icons.Lock
    SettingsSection.Sessions -> Icons.Shield
    SettingsSection.Updates -> Icons.RefreshCw
    SettingsSection.About -> Icons.Info
}

/** The confirm Sign out… opens (the web's `signOutConfirm`). */
@Composable
fun SignOutDialog(
    phase: SignOutPhase,
    onConfirm: () -> Unit,
    onCancel: () -> Unit,
    onChoose: (SignOutChoice) -> Unit = {},
    onTryAgain: () -> Unit = {},
) {
    if (phase is SignOutPhase.Keys || phase is SignOutPhase.Deleting || phase is SignOutPhase.Said) {
        SignOutKeysDialog(phase, onChoose, onTryAgain, onCancel)
        return
    }
    ConfirmDialog(
        open = phase.open,
        title = SettingsText.SIGN_OUT_TITLE,
        description = SettingsText.SIGN_OUT_BODY,
        confirmLabel = SettingsText.SIGN_OUT,
        onConfirm = onConfirm,
        onCancel = onCancel,
        busy = phase is SignOutPhase.Working,
        error = (phase as? SignOutPhase.Failed)?.message,
    )
}

// ----- notifications -------------------------------------------------------------------------------

/** Settings > Notifications: a draft over the saved settings, with the unsaved-changes bar. */
@Composable
fun NotificationsScreen(
    form: Load<NotificationsForm>,
    actions: NotificationsActions,
    onBack: () -> Unit,
    delivery: Load<DeliveryCard>? = null,
    deliveryActions: DeliveryActions = DeliveryActions(),
    /** This phone's own switch: not part of the form, so it works with no settings loaded. */
    phoneNotifications: Boolean = true,
) {
    val ready = (form as? Load.Ready)?.value
    SettingsFrame(
        title = SettingsSection.Notifications.title,
        onBack = onBack,
        dirty = ready?.dirty == true,
        onFlag = actions.onFlag,
        bar = ready?.takeIf { it.dirty }?.let { current ->
            {
                val invalid = !current.values.valid
                UnsavedBar(
                    text = when {
                        current.saveFailed -> SettingsText.NOTIFICATIONS_SAVE_FAILED
                        invalid -> SettingsText.FIX_FIELDS
                        current.flagged -> SettingsText.CAREFUL
                        else -> SettingsText.unsaved(current.changes)
                    },
                    danger = current.saveFailed || invalid || current.flagged,
                    saving = current.saving,
                    onReset = actions.onReset,
                    onSave = actions.onSave,
                )
            }
        },
    ) {
        SettingsGroup(SettingsText.THIS_PHONE) {
            Switch(
                checked = phoneNotifications,
                onCheckedChange = actions.onPhoneNotifications,
                label = SettingsText.PHONE_NOTIFICATIONS,
                description = SettingsText.PHONE_NOTIFICATIONS_DESCRIPTION,
            )
        }
        if (delivery != null) DeliveryGroup(delivery, deliveryActions)
        when (form) {
            Load.Loading -> SectionSkeleton(SettingsText.NOTIFICATIONS_LOADING)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                SettingsText.NOTIFICATIONS_FAILED,
                action = AlertAction(SettingsText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> {
                form.value.notice?.let { Alert(AlertSeverity.Success, it.text) }
                NotificationsFields(form.value.values, actions, enabled = !form.value.saving)
            }
        }
    }
}

@Composable
private fun NotificationsFields(values: NotificationValues, actions: NotificationsActions, enabled: Boolean) {
    fun edit(change: NotificationValues) = actions.onChange(change)
    SettingsGroup(SettingsText.GENERAL) {
        Switch(
            checked = values.dmNotifications,
            onCheckedChange = { edit(values.copy(dmNotifications = it)) },
            label = SettingsText.DIRECT_MESSAGES,
            description = SettingsText.DIRECT_MESSAGES_DESCRIPTION,
            enabled = enabled,
        )
        values.friendRequests?.let { on ->
            Switch(
                checked = on,
                onCheckedChange = { edit(values.copy(friendRequests = it)) },
                label = SettingsText.FRIEND_REQUESTS,
                description = SettingsText.FRIEND_REQUESTS_DESCRIPTION,
                enabled = enabled,
            )
        }
    }
    SettingsGroup(SettingsText.CHANNELS) {
        RadioGroup(
            label = SettingsText.DEFAULT_FOR_CHANNELS,
            value = values.channelLevel.name,
            onValueChange = { edit(values.copy(channelLevel = ChannelLevel.valueOf(it))) },
            options = ChannelLevel.entries.map { RadioOption(it.name, it.label, it.description) },
            enabled = enabled,
        )
    }
    SettingsGroup(SettingsText.SOUNDS) {
        Switch(
            checked = values.playSound,
            onCheckedChange = { edit(values.copy(playSound = it)) },
            label = SettingsText.NOTIFICATION_SOUNDS,
            description = SettingsText.NOTIFICATION_SOUNDS_DESCRIPTION,
            enabled = enabled,
        )
        if (values.playSound) {
            ListRow(
                SettingsText.SOUNDS_IN_ANDROID_SETTINGS,
                leading = { Icon(Icons.Volume2, size = IconSize.Md) },
                chevron = true,
                enabled = enabled,
                onClick = actions.onOpenSystemSettings,
            )
        }
    }
    SettingsGroup(SettingsText.DO_NOT_DISTURB) {
        Switch(
            checked = values.doNotDisturb,
            onCheckedChange = { edit(values.copy(doNotDisturb = it)) },
            label = SettingsText.DO_NOT_DISTURB,
            description = if (values.doNotDisturb && values.noHours) {
                SettingsText.DO_NOT_DISTURB_ALL_DAY
            } else {
                SettingsText.DO_NOT_DISTURB_DESCRIPTION
            },
            enabled = enabled,
        )
        if (values.doNotDisturb) {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                TextField(
                    values.dndStart,
                    { edit(values.copy(dndStart = it.take(TIME_LENGTH))) },
                    label = SettingsText.FROM,
                    placeholder = if (values.noHours) NO_TIME else DEFAULT_DND_START,
                    error = values.startError,
                    enabled = enabled,
                    modifier = Modifier.weight(1f).testTag("dnd-start"),
                )
                TextField(
                    values.dndEnd,
                    { edit(values.copy(dndEnd = it.take(TIME_LENGTH))) },
                    label = SettingsText.UNTIL,
                    placeholder = if (values.noHours) NO_TIME else DEFAULT_DND_END,
                    error = values.endError,
                    enabled = enabled,
                    modifier = Modifier.weight(1f).testTag("dnd-end"),
                )
            }
        }
    }
}

private const val TIME_LENGTH = 5

/** An empty time with no hours set: a default here would read as the hours in force. */
private const val NO_TIME = "--:--"

// ----- voice & video -------------------------------------------------------------------------------

/** Test tags of the voice section, for the tests. */
object VoiceSettingsTags {
    const val METER = "voice-mic-meter"
    const val ECHO_WARNING = "voice-echo-warning"
}

/** The Volume group: input, output and soundboard volume, then "Play entrance sounds". */
@Composable
internal fun VolumeSettings(model: VoiceSettingsModel, actions: VoiceSettingsActions) {
    SettingsGroup(VoiceSettingsText.VOLUME) {
        Slider(
            label = VoiceSettingsText.INPUT_VOLUME,
            value = model.inputVolume.toFloat(),
            onValueChange = { actions.onInputVolume(Math.round(it)) },
            max = 200f,
            formatValue = { VoiceSettingsText.percent(Math.round(it)) },
        )
        Slider(
            label = VoiceSettingsText.OUTPUT_VOLUME,
            value = model.outputVolume.toFloat(),
            onValueChange = { actions.onOutputVolume(Math.round(it)) },
            max = 200f,
            formatValue = { VoiceSettingsText.percent(Math.round(it)) },
        )
        Slider(
            label = VoiceSettingsText.SOUNDBOARD_VOLUME,
            value = model.soundboardVolume.toFloat(),
            onValueChange = { actions.onSoundboardVolume(Math.round(it)) },
            max = 100f,
            formatValue = {
                if (Math.round(it) == 0) VoiceSettingsText.SOUNDBOARD_OFF else VoiceSettingsText.percent(Math.round(it))
            },
        )
        model.entrance?.let {
            Switch(checked = it.on, onCheckedChange = actions.onEntranceSounds, label = it.label, description = it.help)
        }
    }
}

/**
 * Settings > Voice & video on a phone, each change applied as you go (Discord's mobile voice
 * settings): processing, input sensitivity with the mic's level, the two volumes, the mic's
 * quality and the camera's data saver.
 */
@Composable
fun VoiceSettingsScreen(model: VoiceSettingsModel, actions: VoiceSettingsActions, onBack: () -> Unit) {
    SettingsFrame(SettingsSection.Voice.title, onBack) {
        SettingsGroup(VoiceSettingsText.INPUT_MODE) {
            RadioGroup(
                label = VoiceSettingsText.INPUT_MODE,
                labelHidden = true,
                value = model.inputMode.name,
                onValueChange = { actions.onInputMode(InputModeChoice.valueOf(it)) },
                options = InputModeChoice.entries.map { RadioOption(it.name, it.label, it.description) },
            )
        }
        model.telecom?.let { telecom ->
            SettingsGroup(VoiceSettingsText.DM_CALLS) {
                Switch(
                    checked = telecom,
                    onCheckedChange = actions.onTelecom,
                    label = VoiceSettingsText.TELECOM,
                    description = VoiceSettingsText.TELECOM_DESCRIPTION,
                )
            }
        }
        SettingsGroup(VoiceSettingsText.PROCESSING) {
            Switch(
                checked = model.noiseSuppression,
                onCheckedChange = actions.onNoiseSuppression,
                label = VoiceSettingsText.NOISE,
                description = VoiceSettingsText.NOISE_DESCRIPTION,
            )
            Switch(
                checked = model.echoCancellation,
                onCheckedChange = actions.onEchoCancellation,
                label = VoiceSettingsText.ECHO,
                description = VoiceSettingsText.ECHO_DESCRIPTION,
            )
            if (!model.echoCancellation) {
                Alert(
                    AlertSeverity.Warning,
                    VoiceSettingsText.ECHO_OFF_WARNING,
                    modifier = Modifier.testTag(VoiceSettingsTags.ECHO_WARNING),
                    announce = false,
                )
            }
            Switch(
                checked = model.autoGain,
                onCheckedChange = actions.onAutoGain,
                label = VoiceSettingsText.AUTO_GAIN,
                description = VoiceSettingsText.AUTO_GAIN_DESCRIPTION,
            )
        }
        if (model.inputMode == InputModeChoice.PushToTalk) {
            // The threshold does nothing with the gate held shut: say how speaking works instead.
            SettingsGroup(InputModeChoice.PushToTalk.label) {
                Text(VoiceSettingsText.PUSH_TO_TALK_HINT, variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
            SettingsGroup(VoiceSettingsText.MIC_TEST) { MicTest(model, actions) }
        } else {
            SettingsGroup(VoiceSettingsText.SENSITIVITY) {
                Text(VoiceSettingsText.SENSITIVITY_DESCRIPTION, variant = TextVariant.Meta, tone = TextTone.Secondary)
                Slider(
                    label = VoiceSettingsText.THRESHOLD,
                    value = model.sensitivity.toFloat(),
                    onValueChange = { actions.onSensitivity(Math.round(it)) },
                    formatValue = { VoiceSettingsText.sensitivityValue(Math.round(it)) },
                )
                MicTest(model, actions)
            }
        }
        VolumeSettings(model, actions)
        SettingsGroup(VoiceSettingsText.QUALITY) {
            RadioGroup(
                label = VoiceSettingsText.QUALITY,
                labelHidden = true,
                value = model.micQuality.name,
                onValueChange = { actions.onMicQuality(MicQualityChoice.valueOf(it)) },
                options = MicQualityChoice.entries.map { RadioOption(it.name, it.label, it.description) },
            )
            Text(VoiceSettingsText.QUALITY_NOTE, variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
        SettingsGroup(VoiceSettingsText.VIDEO) {
            Switch(
                checked = model.dataSaver,
                onCheckedChange = actions.onDataSaver,
                label = VoiceSettingsText.DATA_SAVER,
                description = VoiceSettingsText.DATA_SAVER_DESCRIPTION,
            )
        }
        SettingsGroup(VoiceSettingsText.CAMERA_TEST) { CameraTest(model.test, actions) }
        CallSoundsSettings(model.callSounds, actions)
    }
}

/** The mic's meter with its Test button: what a call would hear, before one. */
@Composable
fun MicTest(model: VoiceSettingsModel, actions: VoiceSettingsActions) {
    val test = model.test
    MicMeter(model)
    Button(
        if (test.micOn) VoiceSettingsText.STOP_MIC else VoiceSettingsText.TEST_MIC,
        onClick = actions.onMicTest,
        enabled = test.micOn || !test.inCall,
    )
    TestNotes(test.inCall, test.micProblem, VoiceSettingsText.MIC_DENIED, VoiceSettingsText.MIC_FAILED, actions)
}

/** The camera's preview, mirrored from the front camera as a call shows your own. */
@Composable
fun CameraTest(test: DeviceTestModel, actions: VoiceSettingsActions) {
    if (test.cameraOn) {
        VideoTile(
            VoiceParticipant(id = "me", name = "You", self = true),
            GridBucket.Solo,
            test.video,
            modifier = Modifier.fillMaxWidth().height(GridBucket.Solo.maxTile),
            mirror = test.front,
        )
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        Button(
            if (test.cameraOn) VoiceSettingsText.STOP_CAMERA else VoiceSettingsText.TEST_CAMERA,
            onClick = actions.onCameraTest,
            enabled = test.cameraOn || !test.inCall,
        )
        if (test.cameraOn && test.canFlip) {
            Button(VoiceSettingsText.FLIP, onClick = actions.onFlipCamera, variant = ButtonVariant.Text)
        }
    }
    TestNotes(test.inCall, test.cameraProblem, VoiceSettingsText.CAMERA_DENIED, VoiceSettingsText.CAMERA_FAILED, actions)
}

@Composable
private fun TestNotes(inCall: Boolean, problem: TestProblem?, denied: String, failed: String, actions: VoiceSettingsActions) {
    when {
        inCall || problem == TestProblem.Busy -> Text(VoiceSettingsText.TEST_IN_CALL, variant = TextVariant.Meta, tone = TextTone.Secondary)
        problem == TestProblem.Denied -> {
            Alert(AlertSeverity.Warning, denied, announce = true)
            Button(VoiceSettingsText.OPEN_APP_SETTINGS, onClick = actions.onAppSettings, variant = ButtonVariant.Text)
        }
        problem == TestProblem.Failed -> Alert(AlertSeverity.Danger, failed)
        else -> Text(VoiceSettingsText.TEST_PRIVATE, variant = TextVariant.Meta, tone = TextTone.Secondary)
    }
}

/**
 * Settings > Voice & video > Call sounds: one switch for the call's sound cues, then a switch per
 * cue while it is on (desktop's rows, without the ring, which is the phone's ringtone, and without
 * disconnected: nothing plays once a call is over), each with a play button, and their volume.
 * [previewSilenced] is what the last play button found: the phone's ringer kept it silent.
 */
@Composable
fun CallSoundsSettings(sounds: CallSoundsModel, actions: VoiceSettingsActions, previewSilenced: Boolean = false) {
    var silenced by remember { mutableStateOf(previewSilenced) }
    SettingsGroup(VoiceSettingsText.CALL_SOUNDS) {
        Switch(
            checked = sounds.enabled,
            onCheckedChange = actions.onCallSounds,
            label = VoiceSettingsText.PLAY_CALL_SOUNDS,
            description = VoiceSettingsText.CALL_SOUNDS_DESCRIPTION,
        )
        // The rows only while the switch is on, as the notification sound's choice.
        if (sounds.enabled) {
            Slider(
                label = VoiceSettingsText.CALL_SOUNDS_VOLUME,
                value = sounds.volume.toFloat(),
                onValueChange = { actions.onCallSoundsVolume(Math.round(it)) },
                max = 100f,
                formatValue = { VoiceSettingsText.percent(Math.round(it)) },
            )
            if (silenced) {
                Text(VoiceSettingsText.PREVIEW_SILENT, variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
            CallSoundRow.entries.forEach { row ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Switch(
                        checked = row !in sounds.off,
                        onCheckedChange = { actions.onCallSound(row, it) },
                        label = row.label,
                        modifier = Modifier.weight(1f),
                    )
                    IconButton(
                        icon = Icons.Play,
                        label = VoiceSettingsText.preview(row),
                        onClick = { silenced = !actions.onPreviewCallSound(row) },
                    )
                }
            }
        }
    }
}

/**
 * The mic's level against the sensitivity, as the web's meter: the bar fills with the level, a
 * mark stands at the threshold, and the bar is green while the mic would send. Outside a call
 * there is no level, and a line says so.
 */
@Composable
private fun MicMeter(model: VoiceSettingsModel) {
    val level = model.level
    if (level == null) {
        Text(VoiceSettingsText.NO_LEVEL, variant = TextVariant.Meta, tone = TextTone.Secondary, modifier = Modifier.testTag(VoiceSettingsTags.METER))
        return
    }
    val palette = Kit.palette
    val shown = Math.round(level.coerceIn(0f, 100f))
    val sending = model.sending
    Column(
        modifier = Modifier.testTag(VoiceSettingsTags.METER).clearAndSetSemantics {
            contentDescription = VoiceSettingsText.level(shown) + ", " + if (sending) VoiceSettingsText.SENDING else VoiceSettingsText.GATED
        },
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        Box(Modifier.fillMaxWidth().height(METER_HEIGHT).clip(CircleShape).background(palette.hairline)) {
            Box(
                Modifier
                    .fillMaxWidth(shown / 100f)
                    .height(METER_HEIGHT)
                    .clip(CircleShape)
                    .background(if (sending) palette.positive else palette.textDim),
            )
            if (model.sensitivity > 0) {
                Row(Modifier.fillMaxWidth()) {
                    if (model.sensitivity < 100) Box(Modifier.weight(model.sensitivity.toFloat()))
                    Box(Modifier.size(width = METER_MARK, height = METER_HEIGHT).background(palette.text))
                    if (model.sensitivity < 100) Box(Modifier.weight((100 - model.sensitivity).toFloat()))
                }
            }
        }
        Text(
            if (sending) VoiceSettingsText.SENDING else VoiceSettingsText.GATED,
            variant = TextVariant.Meta,
            tone = TextTone.Secondary,
        )
    }
}

private val METER_HEIGHT = Tokens.Space.Sm
private val METER_MARK = Tokens.Space.TwoXs

// ----- appearance ----------------------------------------------------------------------------------

/**
 * Settings > Appearance: mode and "match system", then a grid of themes for dark and one for light
 * (on a server without themes, one colour and intensity). Each change is applied as you go.
 */
@Composable
fun AppearanceScreen(model: AppearanceModel, actions: AppearanceActions, onBack: () -> Unit) {
    SettingsFrame(SettingsSection.Appearance.title, onBack) {
        val themes = model.themes
        val unthemed = themes == null && model.load == AppearanceLoad.Ready
        Text(if (unthemed) SettingsText.APPEARANCE_DESCRIPTION else SharedWords.THEMES_DESCRIPTION, tone = TextTone.Secondary)
        if (model.saveFailed) {
            Alert(
                AlertSeverity.Danger,
                SharedWords.THEME_SAVE_FAILED,
                action = AlertAction(SettingsText.TRY_AGAIN, actions.onRetrySave),
            )
        }
        when (model.load) {
            AppearanceLoad.Loading -> SectionSkeleton(SettingsText.THEMES_LOADING)
            AppearanceLoad.Failed -> Alert(
                AlertSeverity.Danger,
                SettingsText.LOAD_FAILED_BODY,
                title = SharedWords.THEMES_LOAD_FAILED,
                action = AlertAction(SettingsText.TRY_AGAIN, actions.onRetryRead),
            )
            AppearanceLoad.Ready -> {
                ModeSettings(model, actions)
                if (themes == null) {
                    ColourSettings(model, actions)
                } else {
                    themes.grids.forEach { grid ->
                        // Keyed, so what is typed stays with its mode when the order changes.
                        key(grid.mode) { ThemeSettings(grid, themes.strengths, model.matchSystem, actions) }
                    }
                }
            }
        }
    }
}

@Composable
private fun ModeSettings(model: AppearanceModel, actions: AppearanceActions) {
    SettingsGroup(SettingsText.MODE) {
        RadioGroup(
            label = SettingsText.MODE,
            labelHidden = true,
            value = model.mode.name,
            onValueChange = { actions.onMode(ModeChoice.valueOf(it)) },
            options = ModeChoice.entries.map { RadioOption(it.name, it.label) },
            horizontal = true,
            enabled = !model.matchSystem,
        )
        Switch(
            checked = model.matchSystem,
            onCheckedChange = actions.onMatchSystem,
            label = SettingsText.MATCH_SYSTEM,
            description = SettingsText.MATCH_SYSTEM_DESCRIPTION,
        )
    }
}

/** The one colour and intensity, for a server without themes. */
@Composable
private fun ColourSettings(model: AppearanceModel, actions: AppearanceActions) {
    SettingsGroup(SettingsText.COLOUR) {
        ColourPicker(model, actions.onColour)
    }
    SettingsGroup(SettingsText.INTENSITY) {
        RadioGroup(
            label = SettingsText.INTENSITY,
            labelHidden = true,
            value = model.intensity.name,
            onValueChange = { actions.onIntensity(IntensityChoice.valueOf(it)) },
            options = IntensityChoice.entries.map { RadioOption(it.name, it.label, it.description) },
        )
    }
}

/** One mode's grid, and under it what goes with the choice: the custom controls, or "Start from this theme". */
@Composable
private fun ThemeSettings(grid: ThemeGridModel, strengths: List<RadioOption>, matchSystem: Boolean, actions: AppearanceActions) {
    val dark = grid.mode == ModeChoice.Dark
    val title = if (dark) SharedWords.DARK_THEMES else SharedWords.LIGHT_THEMES
    SettingsGroup(title) {
        if (matchSystem) {
            Text(if (dark) SharedWords.USED_WHEN_DARK else SharedWords.USED_WHEN_LIGHT, tone = TextTone.Secondary)
        }
        ThemeGrid(
            label = title,
            selected = grid.selected,
            // The chosen tile again changes nothing.
            onSelect = { if (it != grid.selected) actions.onTheme(grid.mode, it) },
            options = grid.tiles,
        )
        if (grid.canStart) {
            Row {
                Button(SharedWords.START_FROM_THEME, onClick = { actions.onStart(grid.mode) }, variant = ButtonVariant.Soft)
            }
            grid.copyNote?.let { Text(it, tone = TextTone.Secondary) }
        }
        grid.custom?.let { CustomControls(grid.mode, it, strengths, actions) }
    }
}

@Composable
private fun CustomControls(mode: ModeChoice, custom: ThemeCustomModel, strengths: List<RadioOption>, actions: AppearanceActions) {
    val swatches = ACCENT_SWATCHES.map { ColourSwatch(it.hex, it.name) }
    Column(Modifier.padding(top = Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
        ColourField(
            label = SharedWords.BACKGROUND,
            value = custom.background,
            onChange = { hex -> if (hex != null) actions.onCustom(mode, CustomChange.Background(hex)) },
            swatches = swatches,
        )
        ColourField(
            label = SharedWords.ACCENT,
            value = custom.accent,
            onChange = { hex -> if (hex != null) actions.onCustom(mode, CustomChange.Accent(hex)) },
            swatches = swatches,
            helper = SharedWords.ANY_COLOR,
        )
        custom.accentNote?.let {
            Box(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) { Text(it, tone = TextTone.Secondary) }
        }
        RadioGroup(
            label = SharedWords.STRENGTH,
            value = custom.strength,
            onValueChange = { actions.onCustom(mode, CustomChange.Strength(it)) },
            options = strengths,
            horizontal = true,
        )
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            Text(SharedWords.SHADE, variant = TextVariant.Meta, tone = TextTone.Secondary)
            SelectField(
                value = custom.shade,
                onValueChange = { actions.onCustom(mode, CustomChange.Shade(it)) },
                options = custom.shades,
                label = SharedWords.SHADE,
            )
        }
        if (custom.stored) {
            Row { Button(SharedWords.RESET, onClick = { actions.onReset(mode) }, variant = ButtonVariant.Ghost) }
        }
    }
}

/** Settings > Privacy: one switch, saved with the server's settings (desktop's `settings/privacy.rs`). */
@Composable
fun PrivacyScreen(model: PrivacyModel, actions: PrivacyActions, onBack: () -> Unit) {
    SettingsFrame(SettingsSection.Privacy.title, onBack) {
        when {
            model.failedRead -> Alert(
                AlertSeverity.Danger,
                SettingsText.PRIVACY_FAILED_BODY,
                title = SettingsText.PRIVACY_FAILED,
                action = AlertAction(SettingsText.TRY_AGAIN, actions.onRetryRead),
            )
            !model.ready -> SectionSkeleton(SettingsText.PRIVACY_LOADING, rows = 1)
            else -> {
                Switch(
                    checked = model.on,
                    onCheckedChange = actions.onSet,
                    label = SettingsText.REMOTE_CONTENT_LABEL,
                    description = SettingsText.REMOTE_CONTENT_DESCRIPTION,
                    enabled = !model.saving,
                )
                if (model.heldOff) {
                    Alert(
                        AlertSeverity.Danger,
                        SettingsText.PRIVACY_HELD_OFF,
                        action = AlertAction(SettingsText.TRY_AGAIN, actions.onRetrySave),
                    )
                } else if (model.saveFailed) {
                    Alert(AlertSeverity.Danger, SettingsText.PRIVACY_SAVE_FAILED)
                }
                model.replay?.let { replay ->
                    // Stays usable while saving: the last choice wins.
                    Switch(
                        checked = replay.on,
                        onCheckedChange = actions.onKeepVoiceOut,
                        label = replay.label,
                        description = replay.note,
                        enabled = replay.available,
                    )
                    if (replay.saving) Text(SettingsText.REPLAY_SAVING, variant = TextVariant.Small, tone = TextTone.Secondary)
                    replay.problem?.let {
                        Alert(if (replay.available) AlertSeverity.Danger else AlertSeverity.Info, it)
                    }
                }
            }
        }
    }
}

private fun swatchColour(hex: String): Color = Color(0xFF000000L or hex.removePrefix("#").toLong(16))

/** The named accents as swatches, and (on a server that stores one) any colour as `#rrggbb`. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ColourPicker(model: AppearanceModel, onColour: (String) -> Unit) {
    val palette = Kit.palette
    FlowRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        ACCENT_SWATCHES.forEach { swatch ->
            val chosen = swatch.hex.equals(model.colourHex, ignoreCase = true)
            val interaction = remember { MutableInteractionSource() }
            Box(
                modifier = Modifier
                    .minimumInteractiveComponentSize()
                    .semantics {
                        role = Role.RadioButton
                        selected = chosen
                    }
                    .clickable(interaction, indication = null, role = Role.RadioButton) { onColour(swatch.hex) }
                    .semantics(mergeDescendants = true) { contentDescription = swatch.name },
                contentAlignment = Alignment.Center,
            ) {
                Box(
                    Modifier
                        .size(Tokens.Avatar.Md)
                        .clip(CircleShape)
                        .background(swatchColour(swatch.hex))
                        .border(Tokens.Border.Selected, if (chosen) palette.text else Color.Transparent, CircleShape),
                    contentAlignment = Alignment.Center,
                ) {
                    if (chosen) {
                        Icon(Icons.Check, size = IconSize.Md, colour = Color.White, modifier = Modifier.clearAndSetSemantics { })
                    }
                }
            }
        }
    }
    CustomColour(model.colourHex, onColour)
}

@Composable
private fun CustomColour(applied: String, onColour: (String) -> Unit) {
    // What is typed is kept until it is a colour; the applied one shows again once it matches.
    var typed by remember(applied) { mutableStateOf(applied) }
    TextField(
        typed,
        {
            typed = it.take(HEX_LENGTH)
            if (validColour(typed)) onColour(typed.trim().lowercase())
        },
        label = SettingsText.CUSTOM_COLOUR,
        error = if (validColour(typed)) null else SettingsText.COLOUR_ERROR,
        helper = SettingsText.COLOUR_HELPER,
        modifier = Modifier.testTag("custom-colour"),
    )
}

private const val HEX_LENGTH = 7

// ----- sessions ------------------------------------------------------------------------------------

/** Settings > Sessions: every device signed in, a sign-out per other device, and one for all of them. */
@Composable
fun SessionsScreen(
    model: SessionsModel,
    actions: SessionsActions,
    onBack: () -> Unit,
    /** Encrypted chats' part; null where the server has them off, and the page is as without it. */
    e2ee: E2eeSection? = null,
    e2eeActions: E2eeActions = E2eeActions(),
) {
    SettingsFrame(SettingsSection.Sessions.title, onBack) {
        model.notice?.let { notice ->
            Alert(
                if (notice.positive) AlertSeverity.Success else AlertSeverity.Danger,
                notice.text,
                onClose = actions.onDismissNotice,
            )
        }
        Text(SettingsText.SESSIONS_DESCRIPTION, tone = TextTone.Secondary)
        model.signIn?.let { SignInMethods(it, actions) }
        when (val sessions = model.sessions) {
            Load.Loading -> SectionSkeleton(SettingsText.SESSIONS_LOADING, rows = 3)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                SettingsText.SESSIONS_FAILED,
                action = AlertAction(SettingsText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> SessionLists(sessions.value, actions, e2ee, e2eeActions)
        }
        // The state and its ways out don't wait for the list of sessions.
        if (e2ee != null && model.sessions !is Load.Ready) E2eeThisDevice(e2ee, e2eeActions)
    }
    SessionConfirmDialog(model.confirm, actions)
    e2ee?.let { E2eeDialogs(it, e2eeActions) }
}

/** How this account can sign in; changing it is the web page's job. */
@Composable
private fun SignInMethods(model: SignInMethodsModel, actions: SessionsActions) {
    SettingsGroup(model.title) {
        when (val content = model.content) {
            Load.Loading -> SectionSkeleton(model.title, rows = 2)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                content.message,
                title = model.failed,
                action = AlertAction(SettingsText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                val methods = content.value
                ListRow(SignInText.PASSWORD, secondary = methods.passwordLine)
                ListRow(
                    methods.providerLabel,
                    secondary = methods.providerLine,
                    trailing = methods.connected?.let { tag -> { Pill(tag, tone = PillTone.Positive, small = true) } },
                )
                methods.note?.let { Text(it, tone = TextTone.Secondary) }
                methods.changeUrl?.let { url ->
                    Button(methods.changeLabel, onClick = { actions.onChangeSignIn(url) }, fullWidth = true)
                }
            }
        }
    }
}

@Composable
private fun SessionLists(
    sessions: List<SessionItem>,
    actions: SessionsActions,
    e2ee: E2eeSection?,
    e2eeActions: E2eeActions,
) {
    val current = sessions.filter { it.current }
    val rest = sessions.filter { !it.current }
    SettingsGroup(SettingsText.THIS_DEVICE) {
        current.forEach { session ->
            ListRow(
                session.name,
                secondary = session.detail,
                leading = { Icon(Icons.Phone, size = IconSize.Md) },
                below = e2ee?.takeIf { it.reads }?.let {
                    { Text(it.text.canRead, variant = TextVariant.Meta, tone = TextTone.Secondary) }
                },
            )
        }
        if (e2ee != null) E2eeThisDevice(e2ee, e2eeActions)
    }
    SettingsGroup(SettingsText.OTHER_DEVICES) {
        val signedOut = signedOutDevices(e2ee, sessions)
        if (rest.isEmpty() && signedOut.isEmpty()) {
            Text(SettingsText.ALONE, tone = TextTone.Secondary)
        } else {
            // With lines under their names, devices stand further apart.
            val between = if (e2ee == null) Tokens.Space.Xs else Tokens.Space.Sm
            Column(verticalArrangement = Arrangement.spacedBy(between)) {
                rest.forEach { session ->
                    val device = e2ee?.devices?.firstOrNull { it.sessionId == session.id }
                    val row: @Composable ((@Composable ColumnScope.() -> Unit)?) -> Unit = { below ->
                        ListRow(
                            session.name,
                            secondary = session.detail,
                            leading = { Icon(Icons.Phone, size = IconSize.Md) },
                            trailing = {
                                IconButton(
                                    Icons.LogOut,
                                    label = SettingsText.signOutOf(session.name),
                                    onClick = { actions.onAskRevoke(session.id) },
                                    // Until core says more in the row's note, the removal shows here.
                                    loading = device != null && device.removing && device.note == null,
                                )
                            },
                            modifier = Modifier.testTag("session-${session.id}"),
                            below = below,
                        )
                    }
                    if (e2ee == null) row(null) else E2eeSessionRow(e2ee, session, e2eeActions, row)
                }
                if (e2ee != null) E2eeSignedOutRows(e2ee, sessions, e2eeActions)
            }
        }
    }
    if (rest.isNotEmpty()) {
        Button(
            SettingsText.SIGN_OUT_OTHERS,
            onClick = actions.onAskRevokeOthers,
            variant = ButtonVariant.Danger,
            fullWidth = true,
            modifier = Modifier.testTag("sign-out-others"),
        )
    }
}

/** The question before signing a device out, or all the others. */
@Composable
private fun SessionConfirmDialog(confirm: SessionConfirm?, actions: SessionsActions) {
    ConfirmDialog(
        open = confirm != null,
        title = when (confirm) {
            is SessionConfirm.One -> SettingsText.revokeTitle(confirm.device)
            is SessionConfirm.Others -> SettingsText.SIGN_OUT_OTHERS_TITLE
            null -> SettingsText.SIGN_OUT_OTHERS_TITLE
        },
        description = when (confirm) {
            is SessionConfirm.One -> SettingsText.REVOKE_BODY
            is SessionConfirm.Others -> SettingsText.othersBody(confirm.count)
            null -> ""
        },
        confirmLabel = if (confirm is SessionConfirm.One) SettingsText.SIGN_OUT else SettingsText.SIGN_OUT_OTHERS_CONFIRM,
        onConfirm = actions.onConfirm,
        onCancel = actions.onCancel,
        busy = confirm?.busy == true,
        error = confirm?.error,
    )
}

// ----- about ---------------------------------------------------------------------------------------

/**
 * Settings > About: what this build is. Its [AboutModel.version] (from the app module's
 * BuildConfig), the licence, the source repository (opened in the browser, [onOpenSource]) and
 * the third-party licences, whose page ([onOpenLicences]) lists the bundled libraries and their
 * full texts. Below them are the device's log controls: a 24-hour debug switch and Export logs.
 */
@Composable
fun AboutScreen(
    model: AboutModel,
    actions: AboutActions,
    onOpenSource: () -> Unit,
    onOpenLicences: () -> Unit,
    onBack: () -> Unit,
) {
    SettingsFrame(AboutText.TITLE, onBack) {
        SettingsGroup(AboutText.APP) {
            Text(AboutText.version(model.version), tone = TextTone.Secondary)
            Text(AboutText.LICENCE, tone = TextTone.Secondary)
        }
        ListRow(
            AboutText.SOURCE,
            leading = { Icon(Icons.Link, size = IconSize.Md) },
            onClick = onOpenSource,
            modifier = Modifier.testTag(SettingsTags.ABOUT_SOURCE),
        )
        ListRow(
            AboutText.THIRD_PARTY,
            leading = { Icon(Icons.Info, size = IconSize.Md) },
            chevron = true,
            onClick = onOpenLicences,
            modifier = Modifier.testTag(SettingsTags.ABOUT_LICENCES),
        )
        SettingsGroup(AboutText.LOGGING) {
            Switch(
                checked = model.debugLogging,
                onCheckedChange = actions.onDebugLogging,
                label = AboutText.DEBUG_LOGGING,
                description = AboutText.DEBUG_LOGGING_DESCRIPTION,
                modifier = Modifier.testTag(SettingsTags.ABOUT_DEBUG_LOGGING),
            )
            ListRow(
                AboutText.EXPORT_LOGS,
                leading = { Icon(Icons.Download, size = IconSize.Md) },
                busy = model.exporting,
                onClick = actions.onExportLogs,
                modifier = Modifier.testTag(SettingsTags.ABOUT_EXPORT_LOGS),
            )
        }
        model.error?.let {
            Alert(
                AlertSeverity.Danger,
                it,
                onClose = actions.onDismissError,
            )
        }
    }
}

/**
 * Settings > About > Third-party licences: the short list the About page used to hold, then the
 * bundled licences' full texts. [licenceText] is the app module's asset, read there and handed
 * down (the screens module never touches assets); null or blank hides the full texts, leaving the
 * short list.
 */
@Composable
fun LicencesScreen(licenceText: String?, onBack: () -> Unit) {
    SettingsFrame(AboutText.THIRD_PARTY, onBack) {
        SettingsGroup(AboutText.LIBRARIES_TITLE) {
            AboutText.LIBRARIES.forEach { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
        }
        if (!licenceText.isNullOrBlank()) {
            SettingsGroup(AboutText.FULL_LICENCES) {
                SelectionContainer {
                    Text(
                        licenceText,
                        variant = TextVariant.Small,
                        tone = TextTone.Secondary,
                        modifier = Modifier.testTag(SettingsTags.LICENCES_TEXT),
                    )
                }
            }
        }
    }
}

// ----- profile -------------------------------------------------------------------------------------

/**
 * Settings > Profile: display name, status, "About me", and the avatar and banner (no crop: a
 * picture is drawn to cover its shape). A draft over the saved profile, with the unsaved-changes bar.
 */
@Composable
fun ProfileScreen(form: Load<ProfileForm>, actions: ProfileActions, onBack: () -> Unit) {
    val ready = (form as? Load.Ready)?.value
    SettingsFrame(
        title = SettingsSection.Profile.title,
        onBack = onBack,
        dirty = ready?.dirty == true,
        onFlag = actions.onFlag,
        bar = ready?.takeIf { it.dirty }?.let { current ->
            {
                val invalid = current.errors.isNotEmpty()
                UnsavedBar(
                    text = current.saveError ?: when {
                        invalid -> SettingsText.FIX_FIELDS
                        current.uploading != null -> current.uploading
                        current.flagged -> SettingsText.CAREFUL
                        else -> SettingsText.unsaved(current.changes)
                    },
                    danger = current.saveError != null || invalid || current.flagged,
                    saving = current.saving,
                    onReset = actions.onReset,
                    onSave = actions.onSave,
                )
            }
        },
    ) {
        when (form) {
            Load.Loading -> SectionSkeleton(SettingsText.PROFILE_LOADING)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                SettingsText.PROFILE_FAILED,
                action = AlertAction(SettingsText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> {
                form.value.notice?.let { Alert(AlertSeverity.Success, it.text) }
                ProfileFields(form.value, actions)
            }
        }
    }
}

@Composable
private fun ProfileFields(form: ProfileForm, actions: ProfileActions) {
    Text(SettingsText.PROFILE_DESCRIPTION, tone = TextTone.Secondary)
    SettingsGroup(SettingsText.PREVIEW) {
        Card {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                val name = form.draft.displayName.trim().ifEmpty { form.username }
                // What Save would leave: the saved picture, the picked one (once decoded), or none.
                Avatar(
                    name,
                    colour = personColour(form.id.ifEmpty { form.username }),
                    size = AvatarSize.Lg,
                    decorative = true,
                    picture = form.avatarFileId.takeIf { form.avatar.kind == PictureKind.Keep },
                    bitmap = form.pickedAvatar.takeIf { form.avatar.kind == PictureKind.Replace },
                )
                Column(Modifier.weight(1f)) {
                    Text(name, variant = TextVariant.Name, truncate = true)
                    Text("@${form.username}", variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
                }
            }
            if (form.draft.status.isNotBlank()) Text(form.draft.status, tone = TextTone.Secondary)
            if (form.draft.bio.isNotBlank()) Text(form.draft.bio, variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
    }
    SettingsGroup(SettingsText.AVATAR) {
        PicturePicker(Picture.Avatar, form.avatar, form.avatarProblem, !form.saving, actions.onPick, actions.onRemove)
    }
    SettingsGroup(SettingsText.BANNER) {
        PicturePicker(Picture.Banner, form.banner, form.bannerProblem, !form.saving, actions.onPick, actions.onRemove)
    }
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg)) {
        TextField(
            form.draft.displayName,
            { actions.onChange(ProfileField.DisplayName, it.take(ProfileLimits.DISPLAY_NAME)) },
            label = SettingsText.DISPLAY_NAME,
            required = true,
            helper = SettingsText.displayNameHelp(form.username),
            error = form.errors[ProfileField.DisplayName],
            enabled = !form.saving,
            modifier = Modifier.testTag("profile-display-name"),
        )
        TextField(
            form.draft.status,
            { actions.onChange(ProfileField.Status, it.take(ProfileLimits.STATUS)) },
            label = SettingsText.STATUS,
            placeholder = SettingsText.STATUS_PLACEHOLDER,
            helper = "${form.draft.status.length}/${ProfileLimits.STATUS}",
            error = form.errors[ProfileField.Status],
            enabled = !form.saving,
            modifier = Modifier.testTag("profile-status"),
        )
        TextField(
            form.draft.bio,
            { actions.onChange(ProfileField.Bio, it.take(ProfileLimits.BIO)) },
            label = SettingsText.ABOUT_ME,
            placeholder = SettingsText.ABOUT_ME_PLACEHOLDER,
            helper = "${form.draft.bio.length}/${ProfileLimits.BIO}",
            error = form.errors[ProfileField.Bio],
            enabled = !form.saving,
            lines = 4,
            modifier = Modifier.testTag("profile-bio"),
        )
    }
}

/** Change and Remove for one picture (a profile's or a community's). A refused file says why under them. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun PicturePicker(
    picture: Picture,
    state: PictureState,
    problem: String?,
    enabled: Boolean,
    onPick: (Picture) -> Unit,
    onRemove: (Picture) -> Unit,
    /** What the [Picture.Avatar] is called here: a community's is its "icon". */
    avatarName: String = SettingsText.AVATAR_NAME,
) {
    val name = if (picture == Picture.Avatar) avatarName else SettingsText.BANNER_NAME
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        if (state.kind == PictureKind.Replace && state.fileName != null) {
            Text(SettingsText.newPicture(name, state.fileName), variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
        } else if (state.kind == PictureKind.Remove) {
            Text(SettingsText.pictureRemoved(name), variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Button(
                SettingsText.changePicture(name),
                onClick = { onPick(picture) },
                startIcon = Icons.Image,
                enabled = enabled,
                modifier = Modifier.testTag("change-$name"),
            )
            if (state.shown) {
                Button(
                    SettingsText.removePicture(name),
                    onClick = { onRemove(picture) },
                    variant = ButtonVariant.Ghost,
                    startIcon = Icons.Trash2,
                    enabled = enabled,
                    modifier = Modifier.testTag("remove-$name"),
                )
            }
        }
        if (problem != null) Alert(AlertSeverity.Danger, problem)
    }
}
