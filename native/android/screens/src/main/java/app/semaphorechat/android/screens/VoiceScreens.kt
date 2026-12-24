// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Overlay
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.SpinnerSize
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.standOutFill
import app.semaphorechat.android.kit.voice.AudioOutputKind
import app.semaphorechat.android.kit.voice.CallControlButton
import app.semaphorechat.android.kit.voice.CallControlStyle
import app.semaphorechat.android.kit.voice.CallTile
import app.semaphorechat.android.kit.voice.FocusedShare
import app.semaphorechat.android.kit.voice.ParticipantGrid
import app.semaphorechat.android.kit.voice.QualityBars
import app.semaphorechat.android.kit.voice.SWITCH_CAMERA
import app.semaphorechat.android.kit.voice.ScreenShareTile
import app.semaphorechat.android.kit.voice.SpeakingAvatar
import app.semaphorechat.android.kit.voice.StreamKind
import app.semaphorechat.android.kit.voice.VideoTileRequest
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.WatchText
import app.semaphorechat.android.kit.voice.icon
import app.semaphorechat.android.kit.voice.live
import app.semaphorechat.android.kit.voice.shownName
import app.semaphorechat.android.kit.voice.tileDemand
import kotlinx.coroutines.delay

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

/** How long a fullscreen share's controls stay up without a touch. */
const val FULLSCREEN_CONTROLS_MS = 3_000L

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

/**
 * One share alone, filling the screen (Discord's mobile fullscreen stream): the screen letterboxed
 * rather than cropped, with the call's mute, deafen and leave in an overlay and the sharer's name
 * and an exit button above them. A tap on the share toggles the overlay, which hides itself after
 * [FULLSCREEN_CONTROLS_MS] without a touch. While it is open, [window] turns the activity landscape,
 * hides the system bars and keeps the screen on, and Back leaves to the large view.
 */
@Composable
fun FullscreenShare(
    model: VoiceCallModel,
    sharer: VoiceParticipant,
    window: FullscreenWindow = NoFullscreenWindow,
    onExit: () -> Unit,
    onMute: () -> Unit,
    onDeafen: () -> Unit,
    onLeave: () -> Unit,
    /** Resume a DM call the phone put on hold: it takes the mic button's place. */
    onResume: () -> Unit,
    modifier: Modifier = Modifier,
    onVideoTiles: (List<VideoTileRequest>) -> Unit = {},
    /** The controls start up; a story shows the share alone with false. */
    controlsVisible: Boolean = true,
    /** Stop watching, beside the exit button; none without it. */
    onStopWatching: (() -> Unit)? = null,
) {
    var controls by rememberSaveable { mutableStateOf(controlsVisible) }
    var touched by remember { mutableIntStateOf(0) }
    val currentWindow by rememberUpdatedState(window)
    DisposableEffect(Unit) {
        currentWindow.enter()
        // Back, the exit button, the share ending and the call ending all leave this composition.
        onDispose { currentWindow.exit() }
    }
    LaunchedEffect(controls, touched) {
        if (controls) {
            delay(FULLSCREEN_CONTROLS_MS)
            controls = false
        }
    }
    BackHandler(enabled = true) { onExit() }
    val palette = Kit.palette
    BoxWithConstraints(modifier.fillMaxSize().testTag(VoiceCallText.FULLSCREEN_TAG).background(palette.standOutFill(Kit.surface))) {
        val density = LocalDensity.current
        val widthPx = with(density) { maxWidth.roundToPx() }
        val heightPx = with(density) { maxHeight.roundToPx() }
        // The share fills the screen at its own size: the video letterboxes itself.
        val demand = tileDemand(CallTile.Screen(sharer), widthPx, heightPx, focused = true)
        LaunchedEffect(demand) { onVideoTiles(listOfNotNull(demand)) }
        ScreenShareTile(
            sharer,
            Modifier.fillMaxSize(),
            focused = true,
            compact = true,
            showName = false,
            clickLabel = if (controls) VoiceCallText.HIDE_CONTROLS else VoiceCallText.SHOW_CONTROLS,
            onClick = {
                touched++
                controls = !controls
            },
        )
        if (controls) {
            val ready = model.status != CallStatus.Connecting
            val off = micOff(model)
            Island(
                modifier = Modifier.align(Alignment.TopCenter).padding(Tokens.Space.Md),
                padding = SurfacePadding.Md,
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                ) {
                    IconButton(
                        icon = Icons.X,
                        label = VoiceCallText.EXIT_FULLSCREEN,
                        onClick = {
                            touched++
                            onExit()
                        },
                    )
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Tokens.Space.TwoXs)) {
                        Text(sharer.shownName(), variant = TextVariant.Title, heading = true, truncate = true)
                        if (model.onHold) {
                            Box(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
                                Text(voiceStatusLine(model), variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
                            }
                            callErrorLine(model)?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Danger) }
                        }
                    }
                    onStopWatching?.let { stop ->
                        IconButton(
                            icon = Icons.EyeOff,
                            label = WatchText.STOP_WATCHING_STREAM,
                            onClick = {
                                touched++
                                stop()
                            },
                        )
                    }
                }
            }
            Island(
                modifier = Modifier.align(Alignment.BottomCenter).padding(Tokens.Space.Md),
                padding = SurfacePadding.Md,
            ) {
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceEvenly,
                    verticalAlignment = Alignment.Top,
                ) {
                    if (model.onHold) {
                        ResumeButton {
                            touched++
                            onResume()
                        }
                    } else {
                        CallControlButton(
                            icon = if (off) Icons.MicOff else Icons.Mic,
                            label = micButtonLabel(model),
                            caption = if (off) VoiceCallText.MUTED else VoiceCallText.MUTE,
                            style = if (off) CallControlStyle.Active else CallControlStyle.Normal,
                            stateDescription = if (off) VoiceCallText.MUTED else VoiceCallText.LIVE,
                            enabled = ready && !model.serverMuted,
                            dimWhenDisabled = !model.serverMuted,
                            onClick = {
                                touched++
                                onMute()
                            },
                        )
                    }
                    CallControlButton(
                        icon = if (model.deafened) Icons.HeadphoneOff else Icons.Headphones,
                        label = if (model.deafened) VoiceCallText.UNDEAFEN else VoiceCallText.DEAFEN,
                        caption = if (model.deafened) VoiceCallText.DEAFENED else VoiceCallText.DEAFEN,
                        style = if (model.deafened) CallControlStyle.Active else CallControlStyle.Normal,
                        stateDescription = if (model.deafened) VoiceCallText.DEAFENED else VoiceCallText.HEARING,
                        enabled = ready,
                        onClick = {
                            touched++
                            onDeafen()
                        },
                    )
                    CallControlButton(
                        icon = Icons.PhoneOff,
                        label = VoiceCallText.LEAVE_CALL,
                        caption = VoiceCallText.LEAVE,
                        style = CallControlStyle.Danger,
                        onClick = {
                            touched++
                            onLeave()
                        },
                    )
                }
            }
        }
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

/** Resume, where Mute is, while the phone holds the call; before push to talk, listen-only and a moderator's mute. */
@Composable
private fun ResumeButton(onResume: () -> Unit) {
    CallControlButton(
        icon = Icons.Play,
        label = VoiceCallText.RESUME,
        caption = VoiceCallText.RESUME,
        onClick = onResume,
    )
}

@Composable
private fun CallControls(
    model: VoiceCallModel,
    onMute: () -> Unit,
    onDeafen: () -> Unit,
    onCamera: () -> Unit,
    onLeave: () -> Unit,
    onPushToTalk: (Boolean) -> Unit,
    onResume: () -> Unit,
) {
    val ready = model.status != CallStatus.Connecting
    // Core's ParticipantView reports you muted only for your own mute: deafening leaves the mic on.
    val off = micOff(model)
    Row(
        modifier = Modifier.fillMaxWidth().semantics { },
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.Top,
    ) {
        if (model.onHold) {
            // Held by the phone: Resume takes Mute's place (the deafen button resumes too).
            ResumeButton(onResume)
        } else if (model.pushToTalk) {
            if (pushToTalkCanHold(model)) {
                // Hold to talk, as Discord's mobile call bar has it: a release or a cancel closes it.
                CallControlButton(
                    icon = Icons.Mic,
                    label = pushToTalkButtonLabel(model),
                    caption = pushToTalkCaption(model),
                    style = if (model.pushToTalkHeld) CallControlStyle.Active else CallControlStyle.Normal,
                    stateDescription = pushToTalkButtonState(model),
                    enabled = pushToTalkButtonEnabled(model),
                    held = model.pushToTalkHeld,
                    onHold = onPushToTalk,
                    // TalkBack's click toggles the hold through onHold; a plain tap does nothing else.
                    onClick = {},
                )
            } else {
                // The mic is muted or not allowed: the talk button is a tap that unmutes or asks
                // for the permission, as Mute is. A moderator's mute leaves it disabled.
                CallControlButton(
                    icon = Icons.MicOff,
                    label = micButtonLabel(model),
                    caption = VoiceCallText.MUTED,
                    style = if (off) CallControlStyle.Active else CallControlStyle.Normal,
                    stateDescription = pushToTalkButtonState(model),
                    enabled = pushToTalkButtonEnabled(model),
                    dimWhenDisabled = !model.serverMuted,
                    onClick = onMute,
                )
            }
        } else {
            CallControlButton(
                icon = if (off) Icons.MicOff else Icons.Mic,
                label = micButtonLabel(model),
                caption = if (off) VoiceCallText.MUTED else VoiceCallText.MUTE,
                style = if (off) CallControlStyle.Active else CallControlStyle.Normal,
                stateDescription = if (off) VoiceCallText.MUTED else VoiceCallText.LIVE,
                enabled = ready && !model.serverMuted,
                dimWhenDisabled = !model.serverMuted,
                onClick = onMute,
            )
        }
        CallControlButton(
            icon = if (model.deafened) Icons.HeadphoneOff else Icons.Headphones,
            label = if (model.deafened) VoiceCallText.UNDEAFEN else VoiceCallText.DEAFEN,
            caption = if (model.deafened) VoiceCallText.DEAFENED else VoiceCallText.DEAFEN,
            style = if (model.deafened) CallControlStyle.Active else CallControlStyle.Normal,
            stateDescription = if (model.deafened) VoiceCallText.DEAFENED else VoiceCallText.HEARING,
            enabled = ready,
            onClick = onDeafen,
        )
        CallControlButton(
            icon = if (model.cameraOn) Icons.Video else Icons.VideoOff,
            label = cameraButtonLabel(model),
            caption = VoiceCallText.CAMERA,
            style = if (model.cameraOn) CallControlStyle.Active else CallControlStyle.Normal,
            stateDescription = cameraButtonState(model),
            enabled = ready,
            onClick = onCamera,
        )
        CallControlButton(
            icon = Icons.PhoneOff,
            label = VoiceCallText.LEAVE_CALL,
            caption = VoiceCallText.LEAVE,
            style = CallControlStyle.Danger,
            onClick = onLeave,
        )
    }
}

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
                ListRow(
                    person.name,
                    leading = { SpeakingAvatar(person.name, colourId = person.id, size = AvatarSize.Md, speaking = person.speaking, picture = person.avatarFileId) },
                )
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
        model.elsewhere?.takeIf { model.mode != JoinMode.None }?.let {
            Text(elsewhereNote(it), variant = TextVariant.Meta, tone = TextTone.Secondary, modifier = Modifier.fillMaxWidth())
        }
    }
}

/**
 * The "call ended" notice (the desktop's `ended_notice`): what happened, with Retry when the call
 * was lost while reconnecting, and Dismiss.
 */
@Composable
fun CallEndedNotice(
    model: CallEndedModel,
    onRetry: () -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Alert(
        severity = if (model.whileReconnecting) AlertSeverity.Danger else AlertSeverity.Info,
        title = callEndedTitle(model),
        message = callEndedMessage(model),
        action = if (model.retry()) AlertAction("Retry", onRetry) else null,
        onClose = onDismiss,
        modifier = modifier,
    )
}

/**
 * "Microphone access is off": shown when the mic button is pressed in a call whose permission the
 * system will not ask for again. Open settings goes to the app's page there.
 */
@Composable
fun MicSettingsSheet(
    open: Boolean,
    onOpenSettings: () -> Unit,
    onClose: () -> Unit,
    title: String = MIC_SETTINGS_TITLE,
    text: String = MIC_SETTINGS_TEXT,
) {
    Sheet(open = open, onClose = onClose, title = title) {
        Text(text, tone = TextTone.Secondary, modifier = Modifier.fillMaxWidth())
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Button(label = VoiceCallText.OPEN_SETTINGS, onClick = onOpenSettings, variant = ButtonVariant.Primary, size = ButtonSize.Lg, fullWidth = true)
            Button(label = VoiceCallText.NOT_NOW, onClick = onClose, variant = ButtonVariant.Soft, size = ButtonSize.Lg, fullWidth = true)
        }
    }
}

/**
 * The same sheet for a camera the system will not ask about again: it says why the camera stays
 * off and opens the app's page in Settings.
 */
@Composable
fun CameraSettingsSheet(open: Boolean, onOpenSettings: () -> Unit, onClose: () -> Unit) {
    MicSettingsSheet(
        open = open,
        onOpenSettings = onOpenSettings,
        onClose = onClose,
        title = CAMERA_SETTINGS_TITLE,
        text = CAMERA_SETTINGS_TEXT,
    )
}
