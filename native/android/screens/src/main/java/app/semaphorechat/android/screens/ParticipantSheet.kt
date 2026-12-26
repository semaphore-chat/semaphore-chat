// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Slider
import app.semaphorechat.android.kit.Switch
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.voice.SpeakingAvatar
import app.semaphorechat.android.kit.voice.StreamKind
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.WatchText
import kotlin.math.roundToInt

/**
 * What a press on someone in a call can do (the web's `RoomUserMenu`, desktop's voice `menu.rs`).
 * The app's are the voice store's calls; stories and tests pass their
 * own. Ids are participant identities (user ids).
 */
class ParticipantActions(
    val open: (String) -> Unit = {},
    val close: () -> Unit = {},
    /** A volume while the slider moves: heard at once, not kept yet. */
    val setVolume: (String, Int) -> Unit = { _, _ -> },
    /** The slider let go: the volume it ended on is kept for next time. */
    val saveVolume: (String) -> Unit = {},
    val setStreamVolume: (String, Int) -> Unit = { _, _ -> },
    val saveStreamVolume: (String) -> Unit = {},
    /** The share's speaker button: its sound at 0% (true) or back to 100%, kept at once. */
    val muteStream: (String, Boolean) -> Unit = { _, _ -> },
    /** "Mute for me": silence (0%) or back to 100%, kept at once. */
    val setMutedForMe: (String, Boolean) -> Unit = { _, _ -> },
    /** "Mute soundboard": their sounds are silent on this device, kept at once. */
    val setSoundboardMuted: (String, Boolean) -> Unit = { _, _ -> },
    val viewProfile: (String) -> Unit = {},
    val serverMute: (String, Boolean) -> Unit = { _, _ -> },
    /** "Remove from call" pressed: the confirm comes up. */
    val askRemove: (String) -> Unit = {},
    val cancelRemove: () -> Unit = {},
    val confirmRemove: () -> Unit = {},
    /** Watch (true) or Stop watching (false) someone's camera or screen share, by their id. */
    val watch: (String, StreamKind, Boolean) -> Unit = { _, _, _ -> },
    /** More rows at the end of someone else's sheet: the app's are the call's community's (#1190). */
    val extras: (@Composable ColumnScope.(VoiceParticipant) -> Unit)? = null,
)

const val MUTE_FOR_ME = "Mute for me"
const val MUTE_SOUNDBOARD = "Mute soundboard"
const val USER_VOLUME = "User volume"
const val STREAM_VOLUME = "Stream volume"
const val VIEW_PROFILE = "View profile"
const val REMOVE_FROM_CALL = "Remove from call"
const val VOLUME_MAX = 200

fun serverMuteLabel(serverMuted: Boolean): String = if (serverMuted) "Server unmute" else "Server mute"

fun serverMuteError(name: String, mute: Boolean): String = if (mute) "Couldn't mute $name" else "Couldn't unmute $name"

fun removeTitle(name: String): String = "Remove $name from the call?"

const val REMOVE_TEXT = "They can join again."

fun removeError(name: String): String = "Couldn't remove $name from the call."

/** The line beside their picture in the sheet: what is true of them now. */
fun participantStateLine(person: VoiceParticipant): String {
    val parts = buildList {
        if (person.speaking) add("Speaking")
        if (person.serverMuted) add("Muted by a moderator") else if (person.muted) add("Muted")
        if (person.deafened) add("Deafened")
    }
    return if (parts.isEmpty()) "In the call" else parts.joinToString(" · ")
}

/** Someone else, with "Mute for me" and the volumes. Yours has only "View profile". */
fun showsVolumes(person: VoiceParticipant): Boolean = !person.self

/** "Mute soundboard": someone else in a channel room; a DM has no soundboard. */
fun showsSoundboardMute(person: VoiceParticipant, model: VoiceCallModel): Boolean = !person.self && model.hasSoundboard

/** The stream slider: only while their share carries audio. */
fun showsStreamVolume(person: VoiceParticipant): Boolean = !person.self && person.shareAudio

/** Watch camera / Stop watching camera: someone else's camera that is on. */
fun showsCameraWatch(person: VoiceParticipant): Boolean = !person.self && person.cameraTrack != null

/** Watch stream / Stop watching stream: someone else's screen share. */
fun showsScreenWatch(person: VoiceParticipant): Boolean = !person.self && person.screenTrack != null

fun showsServerMute(person: VoiceParticipant, moderation: CallModeration): Boolean =
    !person.self && person.mayModerate && moderation.canServerMute

fun showsRemove(person: VoiceParticipant, moderation: CallModeration): Boolean =
    !person.self && person.mayModerate && moderation.canRemove

/** The person the sheet is open on; null once they left the call (the sheet closes with them). */
fun sheetPerson(model: VoiceCallModel): VoiceParticipant? =
    model.sheet?.let { state -> model.participants.firstOrNull { it.id == state.id } }

/**
 * Someone's options in a call, as a bottom sheet (Discord's mobile call opens the same from a
 * participant): their picture and state, "Mute for me", "Mute soundboard" (in a channel), "User volume" (0 to 200%), "Stream volume"
 * while their share carries audio, Watch or Stop watching their camera and their screen, "View profile", and for a moderator "Server mute" and "Remove
 * from call" (which asks first), then [ParticipantActions.extras]. On yourself, only "View profile". Draw it last in the call
 * screen's box.
 */
@Composable
fun ParticipantSheet(model: VoiceCallModel, actions: ParticipantActions) {
    val state = model.sheet
    val person = sheetPerson(model)
    Sheet(open = person != null, onClose = actions.close, title = person?.name.orEmpty()) {
        val who = person ?: return@Sheet
        Column(
            modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                SpeakingAvatar(
                    name = who.name,
                    colourId = who.id,
                    size = AvatarSize.Lg,
                    speaking = who.speaking,
                    muted = who.muted,
                    deafened = who.deafened,
                    serverMuted = who.serverMuted,
                    ring = false,
                    picture = who.picture,
                )
                Text(participantStateLine(who), tone = TextTone.Secondary)
            }
            who.replay?.let { Text(it, tone = TextTone.Secondary) }
            if (showsVolumes(who)) {
                Switch(
                    checked = who.volumePercent == 0,
                    onCheckedChange = { actions.setMutedForMe(who.id, it) },
                    label = MUTE_FOR_ME,
                )
                if (showsSoundboardMute(who, model)) {
                    Switch(
                        checked = who.soundboardMuted,
                        onCheckedChange = { actions.setSoundboardMuted(who.id, it) },
                        label = MUTE_SOUNDBOARD,
                    )
                }
                VolumeSlider(
                    USER_VOLUME,
                    who.volumePercent,
                    onChange = { actions.setVolume(who.id, it) },
                    onDone = { actions.saveVolume(who.id) },
                )
                if (showsStreamVolume(who)) {
                    VolumeSlider(
                        STREAM_VOLUME,
                        who.streamVolumePercent,
                        onChange = { actions.setStreamVolume(who.id, it) },
                        onDone = { actions.saveStreamVolume(who.id) },
                    )
                }
            }
            if (showsCameraWatch(who)) {
                Button(
                    if (who.cameraWatched) WatchText.STOP_WATCHING_CAMERA else WatchText.WATCH_CAMERA,
                    onClick = { actions.watch(who.id, StreamKind.Camera, !who.cameraWatched) },
                    variant = ButtonVariant.Soft,
                    startIcon = if (who.cameraWatched) Icons.EyeOff else Icons.Eye,
                    fullWidth = true,
                )
            }
            if (showsScreenWatch(who)) {
                Button(
                    if (who.screenWatched) WatchText.STOP_WATCHING_STREAM else WatchText.WATCH_STREAM,
                    onClick = { actions.watch(who.id, StreamKind.Screen, !who.screenWatched) },
                    variant = ButtonVariant.Soft,
                    startIcon = if (who.screenWatched) Icons.EyeOff else Icons.Eye,
                    fullWidth = true,
                )
            }
            Button(VIEW_PROFILE, onClick = { actions.viewProfile(who.id) }, variant = ButtonVariant.Soft, fullWidth = true)
            if (showsServerMute(who, model.moderation)) {
                Button(
                    serverMuteLabel(who.serverMuted),
                    onClick = { actions.serverMute(who.id, !who.serverMuted) },
                    variant = ButtonVariant.QuietDanger,
                    fullWidth = true,
                )
            }
            state?.muteError?.let { Alert(AlertSeverity.Danger, message = it) }
            if (showsRemove(who, model.moderation)) {
                Button(
                    REMOVE_FROM_CALL,
                    onClick = { actions.askRemove(who.id) },
                    variant = ButtonVariant.QuietDanger,
                    fullWidth = true,
                )
            }
            if (!who.self) actions.extras?.invoke(this, who)
        }
    }
    val removal = state?.removal
    ConfirmDialog(
        open = person != null && removal != null,
        title = removeTitle(person?.name.orEmpty()),
        description = REMOVE_TEXT,
        confirmLabel = "Remove",
        onConfirm = actions.confirmRemove,
        onCancel = actions.cancelRemove,
        busy = removal?.busy == true,
        error = removal?.error,
    )
}

/**
 * A 0 to 200% volume. While a finger drags, the value shown is the finger's and each step is
 * heard at once ([onChange]); [onDone] keeps the last one when it lets go.
 */
@Composable
private fun VolumeSlider(label: String, percent: Int, onChange: (Int) -> Unit, onDone: () -> Unit) {
    var dragging by remember { mutableStateOf<Int?>(null) }
    Slider(
        label = label,
        value = (dragging ?: percent).toFloat(),
        onValueChange = { value ->
            val next = value.roundToInt()
            dragging = next
            onChange(next)
        },
        min = 0f,
        max = VOLUME_MAX.toFloat(),
        formatValue = { "${it.roundToInt()}%" },
        onValueChangeFinished = {
            dragging = null
            onDone()
        },
    )
}
