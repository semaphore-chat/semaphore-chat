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
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.voice.SpeakingAvatar
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember

/** `VoiceJoinMode`: which join controls the channel offers. */
enum class JoinMode { None, ListenOnly, Full }

/**
 * Someone in the room, as far as it is known before joining: [deafened] and [serverMuted] are the
 * server's presence marks. Their own mute is not known from outside the call, so there is no such mark.
 */
data class PrejoinPerson(
    val id: String,
    val name: String,
    val avatarFileId: String? = null,
    val deafened: Boolean = false,
    val serverMuted: Boolean = false,
    /** Core's sentence while their replay keeps the room's voices. */
    val replay: String? = null,
    /** The reader themselves: their row says so. */
    val you: Boolean = false,
)

/** `VoicePreJoinView` plus what the device says about the microphone. */
data class PrejoinModel(
    val roomName: String,
    /** Who is in the call now; `null` until the presence read has come back. */
    val people: List<PrejoinPerson>?,
    val mode: JoinMode,
    /** The user refused the microphone permission: the join can only listen. */
    val micDenied: Boolean = false,
    /** When the community timeout ends, already formatted ("6:12 PM"); `null` without one. */
    val timedOutUntil: String? = null,
    /** The room of the call you are in now, when it is another one. */
    val elsewhere: String? = null,
    /** Core's whole line for a call on another server, shown in place of [elsewhere]'s. */
    val elsewhereServer: String? = null,
    /** The join from this sheet that is running, as its muted flag; `null` when none is. */
    val joiningMuted: Boolean? = null,
)

/** The count under the pre-join's name (the desktop's `count_label`); `null` while loading. */
fun prejoinCountLine(people: List<PrejoinPerson>?): String? = when (people?.size) {
    null -> null
    0 -> "Nobody's here yet"
    1 -> "1 person here"
    else -> "${people.size} people here"
}

/** One button on the pre-join sheet. [muted] is how the join starts. */
data class JoinAction(val label: String, val muted: Boolean, val primary: Boolean)

/**
 * The join buttons: "Join voice" and "Join muted" when you may speak, "Join to listen" when the
 * mic is off for you (a text-only role, a timeout, or the permission refused), none without
 * permission to connect.
 */
fun joinActions(mode: JoinMode, micDenied: Boolean): List<JoinAction> = when {
    mode == JoinMode.None -> emptyList()
    mode == JoinMode.ListenOnly || micDenied -> listOf(JoinAction("Join to listen", muted = true, primary = true))
    else -> listOf(
        JoinAction("Join voice", muted = false, primary = true),
        JoinAction("Join muted", muted = true, primary = false),
    )
}

const val NO_JOIN_PERMISSION = "You don't have permission to join this voice channel."

/** What sits under the join buttons: why the join only listens. */
fun prejoinNote(model: PrejoinModel): String? = when {
    model.mode == JoinMode.None -> null
    model.mode == JoinMode.ListenOnly -> model.timedOutUntil
        ?.let { "You can listen, but you can't speak until $it" }
        ?: "You can listen but not speak here"
    else -> null
}

/** The pre-join shows the way to Settings: the mic is off for good and the room would let us speak. */
fun showMicSettingsAlert(model: PrejoinModel): Boolean = model.micDenied && model.mode == JoinMode.Full

const val MIC_OFF_ALERT = "Microphone access is off, so you'll join to listen."

/** "You're in “X”. Joining moves you here." */
fun elsewhereNote(room: String): String = "You're in “$room”. Joining moves you here."

/**
 * The pre-join sheet's content (the web's `RoomPreJoin`, in the kit's [Sheet] with the room's
 * name as its title): who is in the room, then the join buttons for what you may do here, and
 * the note under them. Nothing joins by itself: the only join is a press.
 */
@Composable
fun ColumnScope.PrejoinContent(
    model: PrejoinModel,
    onJoin: (muted: Boolean) -> Unit,
    onOpenSettings: () -> Unit = {},
) {
    prejoinCountLine(model.people)?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
    model.people?.takeIf { it.isNotEmpty() }?.let { people ->
        Column(Modifier.fillMaxWidth().heightIn(max = 152.dp).verticalScroll(rememberScrollState())) {
            people.forEach { person ->
                var replayShown by remember(person.id) { mutableStateOf(false) }
                ListRow(
                    person.name,
                    primarySuffix = SharedWords.YOU_SUFFIX.trim().takeIf { person.you },
                    suffixInName = true,
                    // One stop for TalkBack: the name, then the marks.
                    modifier = Modifier.semantics(mergeDescendants = true) {},
                    leading = { SpeakingAvatar(person.name, colourId = person.id, size = AvatarSize.Md, picture = person.avatarFileId) },
                    trailing = {
                        VoiceMarks(
                            PersonItem(person.id, person.name, deafened = person.deafened, serverMuted = person.serverMuted, replay = person.replay),
                            isLive = false,
                        ) { replayShown = !replayShown }
                    },
                )
                ReplayLine(person.replay.takeIf { replayShown })
            }
        }
    }
    val actions = joinActions(model.mode, model.micDenied)
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        if (model.mode == JoinMode.None) {
            Text(NO_JOIN_PERMISSION, tone = TextTone.Secondary, modifier = Modifier.fillMaxWidth())
        }
        actions.forEach { action ->
            Button(
                label = action.label,
                onClick = { onJoin(action.muted) },
                variant = if (action.primary) ButtonVariant.Primary else ButtonVariant.Soft,
                size = ButtonSize.Lg,
                startIcon = when {
                    action.label == "Join to listen" -> Icons.Headphones
                    action.muted -> Icons.MicOff
                    else -> Icons.Mic
                },
                fullWidth = true,
                loading = model.joiningMuted == action.muted,
                enabled = model.joiningMuted == null || model.joiningMuted == action.muted,
            )
        }
        if (showMicSettingsAlert(model)) {
            Alert(AlertSeverity.Info, MIC_OFF_ALERT, action = AlertAction(VoiceCallText.OPEN_SETTINGS, onOpenSettings))
        }
        prejoinNote(model)?.let {
            Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary, modifier = Modifier.fillMaxWidth())
        }
        (model.elsewhereServer ?: model.elsewhere?.let(::elsewhereNote))?.takeIf { model.mode != JoinMode.None }?.let {
            Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary, modifier = Modifier.fillMaxWidth())
        }
    }
}
