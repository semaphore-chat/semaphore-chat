// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Overlay
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.SpinnerSize
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.voice.AudioOutputKind
import app.semaphorechat.android.kit.voice.FocusedShare
import app.semaphorechat.android.kit.voice.ParticipantGrid
import app.semaphorechat.android.kit.voice.QualityBars
import app.semaphorechat.android.kit.voice.SWITCH_CAMERA
import app.semaphorechat.android.kit.voice.StreamKind
import app.semaphorechat.android.kit.voice.VideoTileRequest
import app.semaphorechat.android.kit.voice.icon
import app.semaphorechat.android.kit.voice.live

/** The call screen's control names and states, shared with the tests. */
object VoiceCallText {
    const val AUDIO_OUTPUT = "Audio output"
    const val MUTE = "Mute"
    const val MUTED = "Muted"
    const val LIVE = "Live"
    const val DEAFEN = "Deafen"
    const val UNDEAFEN = "Undeafen"
    const val DEAFENED = "Deafened"
    const val HEARING = "Hearing"
    const val CAMERA = "Camera"
    const val RESUME = "Resume"
    const val LEAVE_CALL = "Leave call"
    const val LEAVE = "Leave"
    const val OPEN_SETTINGS = "Open settings"
    const val NOT_NOW = "Not now"
    const val EXIT_FULLSCREEN = "Exit fullscreen"
    const val FULLSCREEN_TAG = "fullscreen-share"
    const val SHOW_CONTROLS = "Show controls"
    const val HIDE_CONTROLS = "Hide controls"
}

/**
 * The voice room while you are in it, or joining (the web's `RoomCall` and `RoomControls`): the
 * room's name and status on top with the audio output beside them (as Discord has it), the people
 * and their screen shares as a grid, then mute, deafen, camera and leave, and the error
 * line when core has one. The controls come up as soon as the call exists; while it connects only
 * Leave works.
 *
 * Streams are opt-in: someone's camera or share downloads nothing until Watch ([ParticipantActions.watch]).
 * A press of someone's screen share watches it if need be and shows it large ([FocusedShare]) until
 * it is pressed again, Back is pressed, Stop watching is pressed, or the share ends; going from it to
 * another share stops watching it. Its Fullscreen button shows it alone ([FullscreenShare]), leaving
 * again on Back, its exit button, or when the share or the call ends. [focusedShare] opens a story
 * on it. A press of someone's tile, or a long press of any tile, opens their options
 * ([ParticipantSheet], through [participants]).
 */
@Composable
fun VoiceCallScreen(
    model: VoiceCallModel,
    onMute: () -> Unit,
    onDeafen: () -> Unit,
    onCamera: () -> Unit,
    onOutput: () -> Unit,
    onLeave: () -> Unit,
    modifier: Modifier = Modifier,
    onVideoTiles: (List<VideoTileRequest>) -> Unit = {},
    focusedShare: String? = null,
    participants: ParticipantActions = ParticipantActions(),
    /** The overflow (Call options); none without it. */
    onMore: (() -> Unit)? = null,
    /** Opens the soundboard (#1182); no button without it (a DM call, or no right to see sounds). */
    onSoundboard: (() -> Unit)? = null,
    /** The push-to-talk button went down (true) or up, was cancelled, or left the screen (false). */
    onPushToTalk: (Boolean) -> Unit = {},
    /** Switches to the other camera; the button shows while your camera is on. */
    onFlipCamera: () -> Unit = {},
    /** The activity's window while a share is fullscreen; the app supplies it, stories leave it alone. */
    fullscreenWindow: FullscreenWindow = NoFullscreenWindow,
    /** A story opens on the focused share fullscreen. */
    fullscreenOpen: Boolean = false,
    /** Someone whose share was asked for from outside the call view (their row on the home). */
    openShare: String? = null,
    onShareOpened: () -> Unit = {},
    /** Resume a DM call the phone put on hold ([VoiceCallModel.onHold]). */
    onResume: () -> Unit,
) {
    var focusedId by rememberSaveable { mutableStateOf(focusedShare) }
    var fullscreen by rememberSaveable { mutableStateOf(fullscreenOpen) }
    // A share that ended (or someone who left) takes its large view with it, fullscreen included.
    val sharer = model.participants.firstOrNull { it.id == focusedId && it.screenTrack != null && !it.self }
    // Forget the focus once its sharer is gone: the same person sharing again opens in the grid,
    // not large by itself. A call that ends lets go of the share too.
    LaunchedEffect(sharer == null, model.status) {
        if (sharer == null || model.status == CallStatus.Disconnected) {
            focusedId = null
            fullscreen = false
        }
    }
    // Watch stream and View large are one press, as Discord's tap on a stream.
    // Going to another share from a large one stops watching the one left, as Discord does: it must
    // not keep playing, sound included. Going back to the grid keeps watching.
    val openLarge = { id: String ->
        sharer?.id?.takeIf { it != id }?.let { participants.watch(it, StreamKind.Screen, false) }
        if (model.participants.any { it.id == id && !it.screenWatched }) {
            participants.watch(id, StreamKind.Screen, true)
        }
        focusedId = id
    }
    // Declared after the forgetting above, so a request on the first frame is not forgotten.
    LaunchedEffect(openShare) {
        val wanted = openShare ?: return@LaunchedEffect
        if (model.participants.any { it.id == wanted && it.live }) openLarge(wanted)
        onShareOpened()
    }
    // Back from the large view returns to the grid; fullscreen handles its own Back.
    BackHandler(enabled = sharer != null && !fullscreen) { focusedId = null }
    // Leaving the call view watches nothing: its tiles' cameras and shares (and share audio) stop
    // downloading until it is open again. Here, not in the grid, so switching between the grid and
    // the large share does not drop and resubscribe a stream.
    val tiles by rememberUpdatedState(onVideoTiles)
    val sheetActions by rememberUpdatedState(participants)
    DisposableEffect(Unit) {
        onDispose {
            tiles(emptyList())
            // Back from the call view takes someone's open options with it.
            sheetActions.close()
        }
    }
    // Stop watching the share shown large: it stops downloading, and the call view goes back to
    // every tile, where the share says Watch stream again.
    val stopWatching = {
        focusedId?.let { participants.watch(it, StreamKind.Screen, false) }
        focusedId = null
        fullscreen = false
    }
    if (fullscreen && sharer != null) {
        // Over the whole Lounge frame when there is one (Compact and Wide), not inside the centre island.
        Overlay(fullscreen = true) {
            FullscreenShare(
                model,
                sharer,
                fullscreenWindow,
                onExit = { fullscreen = false },
                onMute = onMute,
                onDeafen = onDeafen,
                onLeave = onLeave,
                onResume = onResume,
                modifier = modifier,
                onVideoTiles = onVideoTiles,
                onStopWatching = stopWatching,
            )
        }
        return
    }
    PaneBox(modifier) {
        PaneIsland(Modifier.fillMaxSize(), padding = SurfacePadding.Md) {
            CallHeader(model, onOutput, onMore, onSoundboard, onFlipCamera)
            callErrorLine(model)?.let {
                Box(Modifier.padding(top = Tokens.Space.Sm)) { Alert(AlertSeverity.Danger, message = it) }
            }
            callingLine(model)?.let {
                Box(Modifier.padding(top = Tokens.Space.Sm).semantics { liveRegion = LiveRegionMode.Polite }) {
                    Text(it, tone = TextTone.Secondary)
                }
            }
            Box(Modifier.weight(1f).fillMaxWidth().padding(vertical = Tokens.Space.Md)) {
                if (model.participants.isEmpty()) {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        Text(
                            if (model.status == CallStatus.Connecting) "Joining…" else "The room is empty.",
                            tone = TextTone.Secondary,
                        )
                    }
                } else if (sharer != null) {
                    FocusedShare(
                        sharer,
                        model.participants,
                        onBack = { focusedId = null },
                        onVideoTiles = onVideoTiles,
                        onOpenPerson = participants.open,
                        onFullscreen = { fullscreen = true },
                        onStopWatching = stopWatching,
                        onOpenShare = openLarge,
                    )
                } else {
                    ParticipantGrid(
                        model.participants,
                        onVideoTiles = onVideoTiles,
                        onOpenShare = openLarge,
                        onOpenPerson = participants.open,
                        onWatch = { id, kind -> participants.watch(id, kind, true) },
                    )
                }
            }
            CallControls(model, onMute, onDeafen, onCamera, onLeave, onPushToTalk, onResume)
        }
        ParticipantSheet(model, participants)
    }
}

@Composable
private fun CallHeader(
    model: VoiceCallModel,
    onOutput: () -> Unit,
    onMore: (() -> Unit)?,
    onSoundboard: (() -> Unit)? = null,
    onFlipCamera: () -> Unit = {},
) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.weight(1f)) { CallTitle(model) }
        // Your connection, always shown in a call (desktop's bar has it too).
        if (model.status == CallStatus.Connected || model.status == CallStatus.Reconnecting) {
            QualityBars(model.selfQuality(), Modifier.padding(horizontal = Tokens.Space.Sm))
        }
        // With your camera on, the call bar can point the other camera at the room.
        if (model.cameraOn) {
            IconButton(
                icon = Icons.SwitchCamera,
                label = SWITCH_CAMERA,
                onClick = onFlipCamera,
                enabled = model.status != CallStatus.Connecting,
            )
        }
        // Beside the output, as Discord has it: the controls' row is full on a narrow phone.
        onSoundboard?.let {
            IconButton(
                icon = Icons.Music,
                label = CallSoundboardText.OPEN,
                onClick = it,
                enabled = model.status != CallStatus.Connecting,
            )
        }
        IconButton(
            icon = (model.output ?: AudioOutputKind.Speaker).icon(),
            label = VoiceCallText.AUDIO_OUTPUT,
            onClick = onOutput,
            enabled = model.status != CallStatus.Connecting,
        )
        // The call's options (Call details), open while it connects too: a slow join is when the
        // details help.
        onMore?.let { IconButton(icon = Icons.EllipsisVertical, label = CallDetailsText.MORE, onClick = it) }
    }
}

@Composable
private fun CallTitle(model: VoiceCallModel) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.TwoXs)) {
        Text(model.roomName, variant = TextVariant.Title, heading = true, truncate = true)
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        ) {
            if (model.status.busy()) Spinner(size = SpinnerSize.Sm)
            // Only the status text is announced: "· N here" changes on every join and leave.
            Box(Modifier.weight(1f, fill = false).semantics { liveRegion = LiveRegionMode.Polite }) {
                Text(
                    voiceStatusLine(model),
                    variant = TextVariant.Meta,
                    tone = TextTone.Secondary,
                    truncate = true,
                )
            }
            if (model.status == CallStatus.Connected) {
                Text(
                    "· " + hereLine(model.participants.size),
                    variant = TextVariant.Meta,
                    tone = TextTone.Secondary,
                    truncate = true,
                )
            }
        }
    }
}

/** "Calling Priya…" while a DM call you are in has nobody else in it yet. */
fun callingLine(model: VoiceCallModel): String? {
    val waiting = model.waitingFor?.takeIf { it.isNotBlank() } ?: return null
    if (model.status != CallStatus.Connected || model.participants.any { !it.self }) return null
    return "Calling $waiting…"
}
