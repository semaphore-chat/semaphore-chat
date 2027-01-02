// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.runtime.State
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.withFrameNanos
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Dialog
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.PasswordField
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.PillTone
import app.semaphorechat.android.kit.RadioGroup
import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Switch
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import kotlinx.coroutines.delay

object E2eeTags {
    const val THIS_DEVICE = "e2ee-this-device"
    const val KEY_FIELD = "e2ee-key"
    const val PASSWORD_FIELD = "e2ee-password"
    fun way(way: E2eeWay) = "e2ee-way-${way.name}"
    fun row(device: String) = "e2ee-row-$device"
    const val LISTED = "e2ee-listed"
    const val RECOVERY = "e2ee-recovery"
    const val KEY_SHOWN = "e2ee-key-shown"
    const val GROUPS_FIELD = "e2ee-groups"
    fun recovery(action: E2eeRecoveryAction) = "e2ee-recovery-${action.name}"
}

private fun phoneName(name: String) =
    listOf("android", "iphone", "ipad", "phone", "mobile", "pixel").any { name.contains(it, ignoreCase = true) }

/** Why encrypted chats are not working here or what is still missing, and the ways out. */
@Composable
internal fun E2eeThisDevice(section: E2eeSection, actions: E2eeActions) {
    if (section.state == null && section.older == null && !section.retry && section.ways.isEmpty() && section.recovery == null) return
    Column(
        modifier = Modifier.testTag(E2eeTags.THIS_DEVICE),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        section.state?.let {
            Alert(if (it.warning) AlertSeverity.Warning else AlertSeverity.Info, it.text, announce = false)
        }
        section.older?.let {
            Alert(AlertSeverity.Info, it.text, onClose = actions.onOlderSeen.takeIf { _ -> it.closable }, announce = false)
        }
        if (section.retry) Button(section.text.tryAgain, actions.onRetry, fullWidth = true, wrap = true)
        section.ways.forEach { way ->
            Button(
                way.label,
                { actions.onWay(way.way) },
                fullWidth = true,
                loading = way.busy,
                wrap = true,
                modifier = Modifier.testTag(E2eeTags.way(way.way)),
            )
        }
        section.recovery?.let { RecoveryBlock(section.text.recoveryKey, it, actions) }
    }
}

/** Where my recovery key stands, and what can be done with it. */
@Composable
private fun RecoveryBlock(title: String, block: E2eeRecoveryBlock, actions: E2eeActions) {
    Column(
        modifier = Modifier.testTag(E2eeTags.RECOVERY),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        Text(title, variant = TextVariant.BodyStrong, heading = true)
        Text(block.line, variant = TextVariant.Meta, tone = TextTone.Secondary)
        block.warning?.let { Alert(AlertSeverity.Warning, it, announce = false) }
        block.buttons.forEach { button ->
            val quiet = button.action == E2eeRecoveryAction.Later || button.action == E2eeRecoveryAction.Remove
            Button(
                button.label,
                { actions.onRecovery(button.action) },
                variant = if (quiet) ButtonVariant.Ghost else ButtonVariant.Soft,
                fullWidth = true,
                loading = button.busy,
                wrap = true,
                modifier = Modifier.testTag(E2eeTags.recovery(button.action)),
            )
        }
    }
}

/** What a row says under its name and date, and its "Send older messages"; drawn in the row. */
@Composable
private fun RowExtras(section: E2eeSection, row: E2eeDeviceRow, name: String, actions: E2eeActions) {
    val words = section.text
    if (row.waiting) Text(words.rowAsk, variant = TextVariant.Meta)
    if (row.listed) Text(words.canRead, variant = TextVariant.Meta, tone = TextTone.Secondary)
    row.note?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
    if (row.waiting) {
        val spoken = section.answerFor(name)
        Button(
            words.answer,
            { actions.onAnswer(row.id) },
            variant = ButtonVariant.Primary,
            size = ButtonSize.Sm,
            loading = row.busy,
            modifier = Modifier.semantics { contentDescription = spoken },
        )
    }
    row.older?.let { older ->
        val spoken = if (older.sending) section.sendingOlderTo(name) else section.sendOlderTo(name)
        Button(
            older.label,
            { actions.onSendOlder(row.id) },
            size = ButtonSize.Sm,
            wrap = true,
            enabled = !older.sending && !row.busy,
            modifier = Modifier.semantics { contentDescription = spoken },
        )
    }
}

/** A signed-in session's row with what encrypted chats say about its device. */
@Composable
internal fun E2eeSessionRow(
    section: E2eeSection,
    session: SessionItem,
    actions: E2eeActions,
    row: @Composable (below: (@Composable ColumnScope.() -> Unit)?) -> Unit,
) {
    val device = section.devices.firstOrNull { it.sessionId == session.id }
    if (device == null) {
        row(null)
        return
    }
    Box(Modifier.testTag(E2eeTags.row(device.id))) {
        row { RowExtras(section, device, session.name, actions) }
    }
}

/** On the list, and no session of it is left to sign out. */
@Composable
internal fun E2eeSignedOutRows(section: E2eeSection, sessions: List<SessionItem>, actions: E2eeActions) {
    signedOutDevices(section, sessions).forEach { device ->
        key(device.id) {
            ListRow(
                section.text.signedOutDevice,
                modifier = Modifier.testTag(E2eeTags.row(device.id)),
                leading = { Icon(Icons.Phone, size = IconSize.Md) },
                trailing = {
                    IconButton(
                        Icons.Trash2,
                        label = "${section.text.remove} ${section.text.signedOutDevice}",
                        onClick = { actions.onRemove(device.id) },
                        loading = device.busy,
                    )
                },
                below = { RowExtras(section, device, section.text.signedOutDevice, actions) },
            )
        }
    }
}

internal fun signedOutDevices(section: E2eeSection?, sessions: List<SessionItem>): List<E2eeDeviceRow> =
    section?.devices.orEmpty().filter { device -> device.listed && sessions.none { it.id == device.sessionId } }

/** A device in a dialog: its whole name, on as many lines as it takes, as it is told apart by it. */
@Composable
private fun DeviceBlock(name: String, under: String?, phone: Boolean, thisDevice: Boolean = false) {
    Row(
        modifier = Modifier.fillMaxWidth().semantics(mergeDescendants = true) {},
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(if (phone) Icons.Smartphone else Icons.Laptop, size = IconSize.Md)
        Column(Modifier.weight(1f)) {
            Text(name)
            under?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
            if (thisDevice) Pill(SettingsText.THIS_DEVICE, tone = PillTone.Accent, small = true)
        }
    }
}

/** An error in a dialog, scrolled to when it appears: on a low screen it may be below the fold. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun NewLine(line: String) {
    val into = remember { BringIntoViewRequester() }
    LaunchedEffect(line) {
        // Once it has its place.
        withFrameNanos { }
        into.bringIntoView()
    }
    Box(Modifier.bringIntoViewRequester(into)) { Alert(AlertSeverity.Danger, line) }
}

/** The dialog the person opened, over Settings > Sessions. */
@Composable
internal fun E2eeDialogs(section: E2eeSection, actions: E2eeActions) {
    val words = section.text
    when (val dialog = section.dialog) {
        null -> Unit
        is E2eeDialog.KeyWarning,
        E2eeDialog.KeyMaking,
        is E2eeDialog.KeyFailed,
        is E2eeDialog.KeyShown,
        is E2eeDialog.KeyCheck,
        E2eeDialog.KeySent,
        is E2eeDialog.KeyRemove,
        -> RecoveryKeyDialogs(words, dialog, actions)
        is E2eeDialog.Recover -> RecoverDialog(words, dialog, actions)
        is E2eeDialog.Choose -> Dialog(
            open = true,
            onClose = actions.onClose,
            title = words.recoveryUse,
            scroll = true,
            content = {
                Alert(AlertSeverity.Warning, words.recoveryFull)
                RadioGroup(
                    words.recoveryFull,
                    value = dialog.selected.orEmpty(),
                    onValueChange = actions.onChoose,
                    options = dialog.devices.map { device ->
                        val under = listOfNotNull(device.detail, device.note).joinToString("\n").ifEmpty { null }
                        RadioOption(device.id, device.name, under, enabled = device.pickable)
                    },
                    labelHidden = true,
                )
            },
        ) {
            Button(words.cancel, actions.onClose, variant = ButtonVariant.Ghost, fullWidth = true)
            Button(
                words.remove,
                actions.onRemoveAndRecover,
                variant = ButtonVariant.Danger,
                fullWidth = true,
                enabled = dialog.selected != null,
            )
        }
        is E2eeDialog.StartOver -> StartOverDialog(words, dialog, actions)
        is E2eeDialog.SetUp -> Dialog(
            open = true,
            // A tap under way stays under way: closing only hides its dialog.
            onClose = actions.onClose,
            title = words.setUpAgain,
            scroll = true,
            content = {
                if (dialog.deletesKeys) Alert(AlertSeverity.Warning, words.setUpAgainDeletes, announce = false)
                Text(words.setUpAgainAsk)
                dialog.line?.let { NewLine(it) }
            },
        ) {
            Button(words.cancel, actions.onClose, variant = ButtonVariant.Ghost, fullWidth = true)
            Button(
                words.setUpAgain,
                actions.onSetUp,
                variant = if (dialog.deletesKeys) ButtonVariant.Danger else ButtonVariant.Primary,
                fullWidth = true,
                wrap = true,
                loading = dialog.busy,
            )
        }
        is E2eeDialog.ServerDevices -> {
            // The button rests when the list is first drawn and each time it changes under the eyes.
            val rested = rested(dialog.doubt to dialog.devices.map { it.id }, dialog.rest)
            Dialog(
                open = true,
                onClose = actions.onClose,
                title = words.useServerDevices,
                scroll = true,
                content = {
                    Alert(AlertSeverity.Warning, words.useServerDevicesAsk, announce = false)
                    Column(Modifier.testTag(E2eeTags.LISTED), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                        dialog.devices.forEach { DeviceBlock(it.name, it.detail, phoneName(it.name), it.thisDevice) }
                    }
                    dialog.line?.let { NewLine(it) }
                },
            ) {
                Button(words.cancel, actions.onClose, variant = ButtonVariant.Ghost, fullWidth = true)
                // The doubt that is on screen with this button, not a newer one.
                Button(
                    words.useServerDevices,
                    { actions.onUseServerDevices(dialog.doubt) },
                    variant = ButtonVariant.Primary,
                    fullWidth = true,
                    wrap = true,
                    loading = dialog.busy,
                    enabled = rested,
                )
            }
        }
    }
}

/** A tap beside a dialog that has the key on it must not lose the key: the scrim takes nothing. */
private val SCRIM_KEEPS = Modifier.pointerInput(Unit) {
    awaitEachGesture {
        awaitFirstDown(pass = PointerEventPass.Initial).consume()
        do {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            event.changes.forEach { it.consume() }
        } while (event.changes.any { it.pressed })
    }
}

/** The key, its groups two to a line. A screen reader reads it when it gets there; nothing announces it. */
@Composable
private fun KeyBlock(key: E2eeSecret) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(Kit.palette.ground, RoundedCornerShape(Tokens.Radius.Island))
            .padding(Tokens.Space.Md)
            .testTag(E2eeTags.KEY_SHOWN)
            .semantics(mergeDescendants = true) {},
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        key.reveal().split('-').chunked(2).forEach { pair ->
            Text(pair.joinToString("  "), variant = TextVariant.Digits, centred = true)
        }
    }
}

/** Making a recovery key, the key, its check and removing it. */
@Composable
private fun RecoveryKeyDialogs(words: E2eeText, dialog: E2eeDialog, actions: E2eeActions) {
    val cancel: @Composable () -> Unit = {
        Button(words.cancel, actions.onClose, variant = ButtonVariant.Ghost, fullWidth = true)
    }
    when (dialog) {
        is E2eeDialog.KeyWarning -> {
            val make = if (dialog.replaces) words.recoveryMakeNew else words.recoveryMake
            Dialog(
                open = true,
                onClose = actions.onClose,
                title = make,
                scroll = true,
                content = {
                    if (dialog.replaces) Alert(AlertSeverity.Warning, words.recoveryReplaces, announce = false)
                    if (dialog.olderFirst) Alert(AlertSeverity.Warning, words.recoveryOlderFirst, announce = false)
                },
            ) {
                cancel()
                Button(make, actions.onMakeKey, variant = ButtonVariant.Primary, fullWidth = true, wrap = true)
            }
        }
        E2eeDialog.KeyMaking -> Dialog(
            open = true,
            onClose = actions.onClose,
            title = words.recoveryKey,
            // Where "Make" was pressed: a second tap of it must not cancel.
            scrimModifier = SCRIM_KEEPS,
            content = {
                Column(Modifier.semantics { contentDescription = words.checking }) { Skeleton(SkeletonShape.TextLines(3)) }
            },
        ) { cancel() }
        is E2eeDialog.KeyFailed -> Dialog(
            open = true,
            onClose = actions.onClose,
            title = words.recoveryKey,
            scroll = true,
            content = { NewLine(dialog.line) },
        ) { cancel() }
        // Cancel and Copy rest when the key is first drawn, as a second tap of "Make" may be on its way.
        is E2eeDialog.KeyShown -> {
            val ready = rested(dialog.draft, dialog.rest)
            Dialog(
                open = true,
                onClose = actions.onClose,
                title = words.recoveryKey,
                scroll = true,
                scrimModifier = SCRIM_KEEPS,
                content = {
                    Text(words.recoveryWriteDown)
                    KeyBlock(dialog.key)
                    if (dialog.replaces) Alert(AlertSeverity.Warning, words.recoveryReplaces, announce = false)
                    Text(words.recoveryHouseKey, tone = TextTone.Secondary)
                },
            ) {
                GuardedButton(words.cancel, ready, 0, actions.onClose, ButtonVariant.Ghost)
                GuardedButton(words.copy, ready, 0, { actions.onCopyKey(dialog.key) }, ButtonVariant.Soft)
                Button(words.recoveryWroteIt, actions.onWroteKey, variant = ButtonVariant.Primary, fullWidth = true, wrap = true)
            }
        }
        is E2eeDialog.KeyCheck -> {
            // Kept here only: not in saved state, and gone with the step.
            var typed by remember { mutableStateOf("") }
            val submit = { if (!dialog.busy && typed.isNotBlank()) actions.onConfirmKey(typed) }
            Dialog(
                open = true,
                // Back goes to the key, as the button does.
                onClose = { if (dialog.busy) actions.onClose() else actions.onBackToKey() },
                title = words.recoveryKey,
                scroll = true,
                scrimModifier = SCRIM_KEEPS,
                content = {
                    TextField(
                        typed,
                        { typed = it.replace("\n", "") },
                        label = words.recoveryCheck,
                        type = TextFieldType.Secret,
                        enabled = !dialog.busy,
                        imeAction = ImeAction.Done,
                        onImeAction = submit,
                        modifier = Modifier.testTag(E2eeTags.GROUPS_FIELD),
                    )
                    dialog.line?.let { NewLine(it) }
                },
            ) {
                cancel()
                Button(words.back, actions.onBackToKey, variant = ButtonVariant.Soft, fullWidth = true, enabled = !dialog.busy)
                Button(
                    words.done,
                    { submit() },
                    variant = ButtonVariant.Primary,
                    fullWidth = true,
                    loading = dialog.busy,
                    enabled = typed.isNotBlank() || dialog.busy,
                )
            }
        }
        E2eeDialog.KeySent -> Dialog(
            open = true,
            onClose = actions.onClose,
            title = words.recoveryKey,
            scroll = true,
            content = { Alert(AlertSeverity.Warning, words.recoverySent) },
        ) {
            Button(words.done, actions.onClose, variant = ButtonVariant.Primary, fullWidth = true)
        }
        is E2eeDialog.KeyRemove -> {
            val guard = pressGuard(rested(dialog.id, dialog.rest), 0)
            Dialog(
                open = true,
                onClose = actions.onClose,
                title = words.removeRecoveryKey,
                scroll = true,
                content = {
                    Alert(AlertSeverity.Warning, words.recoveryRemoveAsk, announce = false)
                    if (dialog.olderFirst) Alert(AlertSeverity.Warning, words.recoveryOlderFirst, announce = false)
                    dialog.line?.let { NewLine(it) }
                },
            ) {
                cancel()
                Button(
                    words.removeRecoveryKey,
                    { if (guard.allows()) actions.onRemoveKey() },
                    variant = ButtonVariant.Danger,
                    fullWidth = true,
                    wrap = true,
                    loading = dialog.busy,
                    enabled = guard.isReady,
                    modifier = guard.modifier,
                )
            }
        }
        else -> Unit
    }
}

/** The question about this device's keys when signing out, their deletion, and what became of them. */
@Composable
internal fun SignOutKeysDialog(
    phase: SignOutPhase,
    onChoose: (SignOutChoice) -> Unit,
    onTryAgain: () -> Unit,
    onCancel: () -> Unit,
) {
    when (phase) {
        is SignOutPhase.Keys -> {
            val ready = rested(Unit, phase.rest)
            // The scrim and Back cancel by the same rule as a button is pressed.
            val scrim = pressGuard(ready, 0)
            Dialog(
                open = true,
                onClose = { if (scrim.allows() && phase.busy == null) onCancel() },
                scrimModifier = scrim.modifier,
                title = SettingsText.SIGN_OUT_TITLE,
                scroll = true,
                content = {
                    phase.warning?.let { Alert(AlertSeverity.Warning, it, announce = false) }
                    phase.notReady?.let { Alert(AlertSeverity.Warning, it, announce = false) }
                    phase.line?.let { NewLine(it) }
                },
            ) {
                Button(phase.cancel, onCancel, variant = ButtonVariant.Ghost, fullWidth = true, enabled = phase.busy == null)
                GuardedButton(
                    phase.keep,
                    ready,
                    0,
                    { onChoose(SignOutChoice.Keep) },
                    ButtonVariant.Soft,
                    loading = phase.busy == SignOutChoice.Keep,
                    enabled = phase.busy != SignOutChoice.Delete,
                )
                GuardedButton(
                    phase.delete,
                    ready,
                    0,
                    { onChoose(SignOutChoice.Delete) },
                    ButtonVariant.Danger,
                    loading = phase.busy == SignOutChoice.Delete,
                    enabled = phase.busy != SignOutChoice.Keep,
                )
            }
        }
        // The keys are going: nothing is left to choose, and nothing closes it.
        is SignOutPhase.Deleting -> Dialog(
            open = true,
            onClose = {},
            title = SettingsText.SIGN_OUT_TITLE,
            scroll = true,
            content = {
                Text(phase.line)
                Skeleton(SkeletonShape.TextLines(2))
            },
        ) {
            phase.tryAgain?.let { Button(it, onTryAgain, variant = ButtonVariant.Soft, fullWidth = true) }
        }
        is SignOutPhase.Said -> Dialog(
            open = true,
            onClose = onCancel,
            title = SettingsText.SIGN_OUT,
            scroll = true,
            content = { Text(phase.line) },
        ) {
            Button(phase.done, onCancel, variant = ButtonVariant.Primary, fullWidth = true)
        }
        else -> Unit
    }
}

/** False until [ms] after [key] was first drawn with this window in front. */
@Composable
private fun rested(key: Any, ms: Long): Boolean {
    val focused = LocalWindowInfo.current.isWindowFocused
    var ready by remember(key, focused) { mutableStateOf(ms <= 0) }
    LaunchedEffect(key, focused, ms) {
        if (!focused || ready) return@LaunchedEffect
        withFrameNanos { }
        delay(ms)
        ready = true
    }
    return ready
}

/**
 * The key is typed here and kept nowhere else: not in saved state, so a recreated screen shows an
 * empty field, and it goes with the dialog or once core has it.
 */
@Composable
private fun RecoverDialog(words: E2eeText, dialog: E2eeDialog.Recover, actions: E2eeActions) {
    var typed by remember { mutableStateOf("") }
    val submit = {
        if (!dialog.busy && typed.isNotBlank() && actions.onRecover(typed)) typed = ""
    }
    Dialog(
        open = true,
        onClose = actions.onClose,
        title = words.recoveryUse,
        scroll = true,
        content = {
            TextField(
                typed,
                { typed = it.replace("\n", "") },
                label = words.recoveryType,
                type = TextFieldType.Secret,
                lines = 2,
                enabled = !dialog.busy,
                imeAction = ImeAction.Done,
                onImeAction = submit,
                modifier = Modifier.testTag(E2eeTags.KEY_FIELD),
            )
            dialog.line?.let { NewLine(it) }
        },
    ) {
        Button(words.cancel, actions.onClose, variant = ButtonVariant.Ghost, fullWidth = true)
        Button(
            words.recoveryUse,
            { submit() },
            variant = ButtonVariant.Primary,
            fullWidth = true,
            wrap = true,
            loading = dialog.busy,
            enabled = typed.isNotBlank() || dialog.busy,
        )
    }
}

@Composable
private fun StartOverDialog(words: E2eeText, dialog: E2eeDialog.StartOver, actions: E2eeActions) {
    var password by remember { mutableStateOf("") }
    val stage = dialog.stage
    val busy = (stage as? E2eeStartStage.Password)?.busy == true
    val submit = {
        if (!busy && password.isNotEmpty() && actions.onStartOver(password)) password = ""
    }
    // Once the password is sent it can't be taken back.
    val close = { if (!busy) actions.onClose() }
    Dialog(
        open = true,
        onClose = close,
        title = words.startOverTitle,
        scroll = true,
        content = {
            if (dialog.notMe) Text(words.wasntMeDo)
            when (stage) {
                E2eeStartStage.Checking -> Column(Modifier.semantics { contentDescription = words.checking }) {
                    Skeleton(SkeletonShape.TextLines(2))
                }
                E2eeStartStage.Browser -> Text(words.startOverInBrowser)
                is E2eeStartStage.Failed -> NewLine(stage.line)
                is E2eeStartStage.Password -> {
                    stage.lost?.let { Alert(AlertSeverity.Warning, it, announce = false) }
                    stage.line?.let { NewLine(it) }
                    PasswordField(
                        password,
                        { password = it },
                        label = words.password,
                        enabled = !busy,
                        imeAction = ImeAction.Done,
                        onImeAction = submit,
                        modifier = Modifier.testTag(E2eeTags.PASSWORD_FIELD),
                    )
                }
            }
        },
    ) {
        if (stage == E2eeStartStage.Browser) {
            Button(words.done, close, variant = ButtonVariant.Primary, fullWidth = true)
        } else {
            Button(words.cancel, close, variant = ButtonVariant.Ghost, fullWidth = true, enabled = !busy)
        }
        if (stage is E2eeStartStage.Password) {
            Button(
                words.startOver,
                { submit() },
                variant = ButtonVariant.Danger,
                fullWidth = true,
                loading = busy,
                enabled = password.isNotEmpty() || busy,
            )
        }
    }
}

/**
 * "New sign-in. Is this you?". A press counts only if it began [guardMs] or more after this
 * revision was first drawn, and no button is focused.
 */
@Composable
fun E2eeQuestionDialog(asking: E2eeAsking, guardMs: Long, actions: E2eeActions) {
    val ready = rested(asking.device to asking.revision, guardMs)
    val close = { actions.onCloseQuestion(asking.device, asking.revision) }
    val busy = asking.saying || asking.refusing
    // Another device's question is another dialog: focus and presses do not carry over.
    key(asking.device) {
        // The scrim and Back close it by the same rule as a button.
        val scrim = pressGuard(ready, asking.revision)
        Dialog(
            open = true,
            onClose = { if (scrim.allows()) close() },
            scrimModifier = scrim.modifier,
            title = asking.title,
            scroll = true,
            watched = false,
            content = {
                DeviceBlock(asking.name, asking.signedIn, asking.phone)
                asking.olderLabel?.let { label ->
                    val guard = pressGuard(ready, asking.revision)
                    Switch(
                        checked = asking.older,
                        onCheckedChange = { if (guard.allows()) actions.onOlder(it) },
                        label = label,
                        description = asking.olderHint,
                        enabled = ready && !busy,
                        modifier = guard.modifier,
                    )
                }
                asking.warning?.let { Alert(AlertSeverity.Warning, it, announce = false) }
                asking.note?.let { Alert(if (asking.noteWarning) AlertSeverity.Warning else AlertSeverity.Info, it) }
                asking.error?.let { NewLine(it) }
            },
        ) {
            asking.done?.let {
                GuardedButton(it, ready, asking.revision, close, ButtonVariant.Primary)
            }
            asking.no?.let {
                GuardedButton(
                    it,
                    ready,
                    asking.revision,
                    { actions.onNo(asking.device) },
                    ButtonVariant.Soft,
                    loading = asking.refusing,
                    enabled = !asking.saying,
                )
            }
            asking.yes?.let {
                GuardedButton(
                    it,
                    ready,
                    asking.revision,
                    { actions.onYes(asking.device, asking.revision) },
                    ButtonVariant.Primary,
                    loading = asking.saying,
                    enabled = !asking.refusing,
                )
            }
        }
    }
}

/**
 * Lets a press through only if it began with [ready] true, on the revision that is still shown.
 * [modifier] sees where a finger's press begins and ends; a press without one (a screen reader,
 * Back) needs only [ready].
 */
private class PressGuard(private val ready: State<Boolean>, private val revision: State<Long>) {
    /** The revision the finger's press began on; [EARLY]: before [ready]. Null: no finger. */
    private var began: Long? = null

    val modifier = Modifier.pointerInput(Unit) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            began = if (ready.value) revision.value else EARLY
            try {
                // The last pass: a click of this press has been handled by then.
                do {
                    val event = awaitPointerEvent(PointerEventPass.Final)
                } while (event.changes.any { it.pressed })
            } finally {
                // Slid off or cancelled, it leaves no mark for a later press.
                began = null
            }
        }
    }

    val isReady: Boolean get() = ready.value

    fun allows(): Boolean {
        val on = began
        return ready.value && (on == null || on == revision.value)
    }

    private companion object {
        const val EARLY = -1L
    }
}

@Composable
private fun pressGuard(ready: Boolean, revision: Long): PressGuard {
    val isReady = rememberUpdatedState(ready)
    val current = rememberUpdatedState(revision)
    return remember { PressGuard(isReady, current) }
}

/** A button that takes no press that began before [ready]. */
@Composable
private fun GuardedButton(
    label: String,
    ready: Boolean,
    revision: Long,
    onClick: () -> Unit,
    variant: ButtonVariant,
    loading: Boolean = false,
    enabled: Boolean = true,
) {
    val guard = pressGuard(ready, revision)
    Button(
        label,
        { if (guard.allows()) onClick() },
        variant = variant,
        fullWidth = true,
        wrap = true,
        loading = loading,
        enabled = enabled && ready,
        modifier = guard.modifier,
    )
}

/**
 * Core's notices and how a tap went, among the app-wide rows at the top. A [E2eeNoticeItem.danger]
 * one stays until it is closed; [onShown] is the app's to close the others after a while.
 */
@Composable
fun E2eeNotices(
    notices: List<E2eeNoticeItem>,
    said: List<E2eeSaid>,
    onSee: (String) -> Unit,
    onDismiss: (String) -> Unit,
    onSaidClose: (E2eeSaid) -> Unit,
) {
    if (notices.isEmpty() && said.isEmpty()) return
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        notices.forEach { notice ->
            key(notice.key) {
                Alert(
                    if (notice.danger) AlertSeverity.Danger else AlertSeverity.Info,
                    notice.text,
                    action = notice.action?.let { AlertAction(it) { onSee(notice.key) } },
                    onClose = { onDismiss(notice.key) },
                )
            }
        }
        said.forEach { line ->
            key(line.about) {
                val severity = if (line.danger) AlertSeverity.Danger else AlertSeverity.Success
                Alert(severity, line.text, onClose = { onSaidClose(line) })
            }
        }
    }
}
