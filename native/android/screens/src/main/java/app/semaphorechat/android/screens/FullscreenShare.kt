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
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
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
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.standOutFill
import app.semaphorechat.android.kit.voice.CallControlButton
import app.semaphorechat.android.kit.voice.CallControlStyle
import app.semaphorechat.android.kit.voice.CallTile
import app.semaphorechat.android.kit.voice.ScreenShareTile
import app.semaphorechat.android.kit.voice.StreamMuteButton
import app.semaphorechat.android.kit.voice.VideoTileRequest
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.WatchText
import app.semaphorechat.android.kit.voice.shownName
import app.semaphorechat.android.kit.voice.tileDemand
import kotlinx.coroutines.delay

/** How long a fullscreen share's controls stay up without a touch. */
const val FULLSCREEN_CONTROLS_MS = 3_000L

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
    /** Mutes (true) or unmutes the share's sound; no button without it, or a share with none. */
    onMuteStream: ((Boolean) -> Unit)? = null,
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
                    onMuteStream?.takeIf { sharer.shareAudio }?.let { mute ->
                        StreamMuteButton(sharer, {
                            touched++
                            mute(it)
                        })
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
