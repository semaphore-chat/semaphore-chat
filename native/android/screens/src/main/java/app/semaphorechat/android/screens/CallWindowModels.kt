// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.ui.unit.IntRect
import app.semaphorechat.android.kit.voice.CallTile
import app.semaphorechat.android.kit.voice.PictureSize
import app.semaphorechat.android.kit.voice.StreamKind
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.live
import kotlin.math.abs

/*
 * The rules of the call's small window (Android's picture-in-picture). Android only, so not core's.
 */

/**
 * What the call page shows that the window cares about: the stream shown large, and where it is (in
 * window pixels; the whole overlay in fullscreen). Both null in the grid.
 */
data class CallPage(val large: LargeStream?, val bounds: IntRect?)

private fun VoiceParticipant.sharePlaying() = live && screenWatched && screenVideo != null

private fun VoiceParticipant.cameraPlaying() = video != null && (self || cameraWatched)

/**
 * The one picture for the window, first match wins: the [large] one, a watched share, the watched
 * camera of [lastSpeaker] (someone else), any watched camera, your own camera. Only pictures already
 * playing: it never starts a Watch. Null for no picture, and then no window opens.
 */
fun windowPicture(people: List<VoiceParticipant>, large: LargeStream?, lastSpeaker: String?): CallTile? {
    large?.let { stream ->
        val person = people.firstOrNull { it.id == stream.personId }
        if (person != null) {
            when (stream.kind) {
                StreamKind.Screen -> if (person.sharePlaying()) return CallTile.Screen(person)
                StreamKind.Camera -> if (person.cameraPlaying()) return CallTile.Person(person)
            }
        }
    }
    people.firstOrNull { it.sharePlaying() }?.let { return CallTile.Screen(it) }
    val others = people.filter { !it.self && it.cameraPlaying() }
    val camera = others.firstOrNull { it.id == lastSpeaker }
        ?: others.firstOrNull()
        ?: people.firstOrNull { it.self && it.cameraPlaying() }
    return camera?.let { CallTile.Person(it) }
}

/** Whether leaving the app now opens the window. A null [page] is any other page of the app. */
fun windowAllowed(call: VoiceCallModel?, page: CallPage?, hasPicture: Boolean): Boolean =
    call != null &&
        (call.status == CallStatus.Connected || call.status == CallStatus.Reconnecting) &&
        !call.onHold &&
        page != null &&
        hasPicture

/** The widest and tallest shapes Android takes: 2.39:1 and 1:2.39. */
private val WIDEST = PictureSize(239, 100)
private val TALLEST = PictureSize(100, 239)
private val DEFAULT_RATIO = PictureSize(16, 9)

/** The window's shape for a picture of [size]: its own, within Android's limits; 16:9 until known. */
fun windowRatio(size: PictureSize?): PictureSize = when {
    size == null || size.width <= 0 || size.height <= 0 -> DEFAULT_RATIO
    size.width * 100L > size.height * 239L -> WIDEST
    size.height * 100L > size.width * 239L -> TALLEST
    else -> size
}

/** Whether the shape [new] is more than 2 % off [old]: less is not worth telling Android. */
fun ratioChanged(old: PictureSize, new: PictureSize): Boolean {
    val before = old.width.toLong() * new.height
    val after = new.width.toLong() * old.height
    return abs(after - before) * 50 > before
}

/** [bounds] cut to the shape [ratio] and centred: the part of the page the window grows out of. */
fun sourceRect(bounds: IntRect, ratio: PictureSize): IntRect {
    val wider = bounds.width.toLong() * ratio.height > bounds.height.toLong() * ratio.width
    val width = if (wider) (bounds.height.toLong() * ratio.width / ratio.height).toInt() else bounds.width
    val height = if (wider) bounds.height else (bounds.width.toLong() * ratio.height / ratio.width).toInt()
    val left = bounds.left + (bounds.width - width) / 2
    val top = bounds.top + (bounds.height - height) / 2
    return IntRect(left, top, left + width, top + height)
}

/** A button under the window. [MicBlocked] is shown disabled. */
enum class WindowButton { Resume, Mute, Unmute, MicBlocked, CameraOff, Leave }

/**
 * The window's buttons in order, three at most. Push to talk can't be held there and the
 * permission can't be asked from there, so neither has a mic button. A mic that failed (Android
 * refused it, or the engine gave it up) is not switched on from there either: the page says why
 * and retries.
 */
fun windowButtons(controls: CallControlsModel, cameraOn: Boolean): List<WindowButton> = listOfNotNull(
    when (controls.mic.action) {
        ControlAction.Resume -> WindowButton.Resume
        ControlAction.TurnOff -> WindowButton.Mute
        ControlAction.TurnOn -> if (controls.mic.state == ControlState.Failed) WindowButton.MicBlocked else WindowButton.Unmute
        ControlAction.None -> WindowButton.MicBlocked
        ControlAction.Hold, ControlAction.AskPermission -> null
    },
    WindowButton.CameraOff.takeIf { cameraOn },
    WindowButton.Leave,
)
