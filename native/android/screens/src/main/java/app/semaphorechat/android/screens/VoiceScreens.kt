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
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.roundToIntRect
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
import app.semaphorechat.android.kit.voice.CallHeaderLayout
import app.semaphorechat.android.kit.voice.CallTile
import app.semaphorechat.android.kit.voice.FocusedStream
import app.semaphorechat.android.kit.voice.ParticipantGrid
import app.semaphorechat.android.kit.voice.QualityBars
import app.semaphorechat.android.kit.voice.SWITCH_CAMERA
import app.semaphorechat.android.kit.voice.StreamKind
import app.semaphorechat.android.kit.voice.VideoTileRequest
import app.semaphorechat.android.kit.voice.icon
import app.semaphorechat.android.kit.voice.live
import app.semaphorechat.android.kit.voice.offersCameraWatch

/** The call screen's control names and states, shared with the tests. */
object VoiceCallText {
    /** The floating window's status while the call rejoins: the whole line would not fit there. */
    const val RECONNECTING = "Reconnecting\u2026"

    const val AUDIO_OUTPUT = "Audio output"
    const val MUTE = "Mute"
    const val MUTED = "Muted"
    const val LIVE = "Live"

    /** Core's word for it too, as the reason of a button that waits for the join. */
    const val JOINING = "Joining…"
    const val TALKING = "Talking"
    const val NOT_TALKING = "Not talking"
    const val HOLD = "Hold"
    const val ON = "On"
    const val OFF = "Off"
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
 * As on Discord, a press of a tile with a picture (a share, or a camera) shows it large
 * ([FocusedStream]) until it is pressed again, Back is pressed, or that camera or share ends or its
 * person leaves; a share not watched yet is watched by the same press. Going from one share to
 * another stops watching the first. A share's Fullscreen button shows it alone ([FullscreenShare]),
 * leaving again on Back, its exit button, or when the share or the call ends. [focusedShare] and
 * [focusedCamera] open a story on one. A press of an avatar's tile, or a long press of any tile,
 * opens their options ([ParticipantSheet], through [participants]). The screen stays on while any
 * tile shows a picture ([KeepScreenOn]).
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
    /** A story opens on someone's camera shown large. */
    focusedCamera: String? = null,
    /** The stream shown large; the app hands in the call's own, so it outlives this page. */
    focus: CallFocus = rememberCallFocus(focusedShare, focusedCamera),
    /** What of this page a small window of the call would show, on each change; null when it goes. */
    onPage: (CallPage?) -> Unit = {},
) {
    var fullscreen by rememberSaveable { mutableStateOf(fullscreenOpen) }
    val toGrid = focus::toGrid
    // A camera or share that ended (or someone who left) takes its large view with it, fullscreen
    // included; so does Stop watching on a camera.
    val focused = focus.tile(model)
    val sharer = (focused as? CallTile.Screen)?.person
    LaunchedEffect(focused == null, model.status) {
        focus.forgetIfGone(model)
        if (model.status == CallStatus.Disconnected || (focused == null && model.status == CallStatus.Connected)) {
            fullscreen = false
        }
    }
    // Keyed by the stream too: the next camera may already be watched by the time it is drawn.
    val cameraWatched = (focused as? CallTile.Person)?.person?.cameraWatched == true
    LaunchedEffect(focus.large, cameraWatched) {
        if (cameraWatched) focus.awaiting = false
    }
    // Watch and view large are one press, as Discord's tap on a stream.
    // Going to another share from a large one, directly or through a camera, stops watching the one
    // left, as Discord does: it must not keep playing, sound included. A camera stops nothing, and
    // neither does going back to the grid.
    val openLarge = { id: String, kind: StreamKind ->
        val person = model.participants.firstOrNull { it.id == id }
        val left = focus.lastShare?.takeIf { last ->
            kind == StreamKind.Screen && last != id && model.participants.any { it.id == last && it.live }
        }
        val watch = person != null &&
            if (kind == StreamKind.Screen) !person.screenWatched else person.offersCameraWatch()
        if (kind == StreamKind.Screen) focus.lastShare = id
        focus.awaiting = watch && kind == StreamKind.Camera
        focus.large = LargeStream(id, kind)
        fullscreen = false
        // Last: the store may answer at once, and it must find the new focus, not let go of it.
        left?.let { participants.watch(it, StreamKind.Screen, false) }
        if (watch) participants.watch(id, kind, true)
    }
    val openShareLarge = { id: String -> openLarge(id, StreamKind.Screen) }
    val openCameraLarge = { id: String -> openLarge(id, StreamKind.Camera) }
    KeepScreenOn(model.status != CallStatus.Disconnected && model.participants.any { it.video != null || it.screenVideo != null })
    // Declared after the forgetting above, so a request on the first frame is not forgotten.
    LaunchedEffect(openShare) {
        val wanted = openShare ?: return@LaunchedEffect
        if (model.participants.any { it.id == wanted && it.live }) openShareLarge(wanted)
        onShareOpened()
    }
    // Back from the large view returns to the grid; fullscreen handles its own Back.
    BackHandler(enabled = focused != null && !fullscreen) { toGrid() }
    // Leaving the call view watches nothing: its tiles' cameras and shares (and share audio) stop
    // downloading until it is open again. Here, not in the grid, so switching between the grid and
    // the large share does not drop and resubscribe a stream.
    // Where the large stream (or the fullscreen share) is. The same place again changes no state,
    // so the page is reported only when it differs.
    var largeBounds by remember { mutableStateOf<IntRect?>(null) }
    val largeModifier = Modifier.onGloballyPositioned { largeBounds = it.boundsInWindow().roundToIntRect() }
    val large = focus.large.takeIf { focused != null }
    val page = CallPage(large, largeBounds.takeIf { large != null })
    val report by rememberUpdatedState(onPage)
    LaunchedEffect(page) { report(page) }
    val tiles by rememberUpdatedState(onVideoTiles)
    val sheetActions by rememberUpdatedState(participants)
    DisposableEffect(Unit) {
        onDispose {
            tiles(emptyList())
            report(null)
            // Back from the call view takes someone's open options with it.
            sheetActions.close()
        }
    }
    // Stop watching the share shown large: it stops downloading, and the call view goes back to
    // every tile, where the share says Watch stream again.
    val stopWatching = {
        focus.large?.let { participants.watch(it.personId, StreamKind.Screen, false) }
        toGrid()
        fullscreen = false
    }
    val muteStream: (Boolean) -> Unit = { muted -> sharer?.let { participants.muteStream(it.id, muted) } }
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
                modifier = modifier.then(largeModifier),
                onVideoTiles = onVideoTiles,
                onStopWatching = stopWatching,
                onMuteStream = muteStream,
                onPushToTalk = onPushToTalk,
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
                            if (model.status == CallStatus.Connecting) VoiceCallText.JOINING else "The room is empty.",
                            tone = TextTone.Secondary,
                        )
                    }
                } else if (focused != null) {
                    FocusedStream(
                        focused,
                        model.participants,
                        onBack = toGrid,
                        onVideoTiles = onVideoTiles,
                        onOpenPerson = participants.open,
                        onFullscreen = { fullscreen = true },
                        onStopWatching = stopWatching,
                        onOpenShare = openShareLarge,
                        onOpenCamera = openCameraLarge,
                        onMuteStream = muteStream,
                        onlySharing = model.onlySharing,
                        largeModifier = largeModifier,
                    )
                } else {
                    ParticipantGrid(
                        model.participants,
                        onVideoTiles = onVideoTiles,
                        onOpenShare = openShareLarge,
                        onOpenPerson = participants.open,
                        onWatch = { id, kind -> participants.watch(id, kind, true) },
                        onOpenCamera = openCameraLarge,
                        onlySharing = model.onlySharing,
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
    CallHeaderLayout(
        name = { Text(model.roomName, variant = TextVariant.Title, heading = true, truncate = true) },
        status = { CallStatusRow(model) },
        actions = {
            Row(verticalAlignment = Alignment.CenterVertically) {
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
        },
    )
}

@Composable
private fun CallStatusRow(model: VoiceCallModel) {
    // Large text wraps (the line has the whole width then); at the usual size it is cut.
    val cut = LocalDensity.current.fontScale <= 1f
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        if (model.status.busy()) Spinner(size = SpinnerSize.Sm)
        // Only the status text is announced: "· N here" changes on every join and leave.
        Box(Modifier.weight(1f, fill = false).semantics { liveRegion = LiveRegionMode.Polite }) {
            Text(voiceStatusLine(model), variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = cut)
        }
        if (model.status == CallStatus.Connected) {
            Text("· " + hereLine(model.participants.size), variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = cut)
        }
    }
}

/** "Calling Priya…" while a DM call you are in has nobody else in it yet. */
fun callingLine(model: VoiceCallModel): String? {
    val waiting = model.waitingFor?.takeIf { it.isNotBlank() } ?: return null
    if (model.status != CallStatus.Connected || model.participants.any { !it.self }) return null
    return "Calling $waiting…"
}
