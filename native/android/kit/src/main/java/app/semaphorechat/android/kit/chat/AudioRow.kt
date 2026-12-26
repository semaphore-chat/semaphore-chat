// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.PointerInputModifierNode
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntSize
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Slider
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.SpinnerSize
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.sliderSnap

/** How one audio attachment's player is doing (the app's controller owns the state). */
enum class AudioPhase {
    /** Nothing is playing: the row offers Play. */
    Idle,
    /** Preparing the file core fetched: the row's button spins. */
    Loading,
    Playing,
    Paused,
    /** Played to its end; Play starts it again. */
    Ended,
    /** It didn't play (or a call took the sound): [AudioPlayback.error] says why. */
    Failed,
}

/**
 * One audio attachment's player as its row draws it: the file it belongs to (null when nothing is
 * playing), how far it got ([positionMs]) and how long it is ([durationMs], 0 until known), and
 * [error] when it failed. One row is active at a time; every other audio row is [AudioPhase.Idle].
 */
data class AudioPlayback(
    val fileId: String? = null,
    val phase: AudioPhase = AudioPhase.Idle,
    val positionMs: Long = 0L,
    val durationMs: Long = 0L,
    val error: String? = null,
    /** The speed's label ("1.5x"), worded by core; empty: no speed button. */
    val speedLabel: String = "",
)

/** The audio row's texts, shared with the tests. */
object AudioText {
    const val PLAY = "Play"
    const val PAUSE = "Pause"
    const val FAILED = "This audio didn't play. Tap Play to try again."
    const val IN_CALL = "You can't play audio during a call."

    fun loading(name: String) = "Loading ${displayName(name)}"
    fun seek(name: String) = "Seek ${displayName(name)}"
    fun play(name: String) = "$PLAY ${displayName(name)}"
    fun pause(name: String) = "$PAUSE ${displayName(name)}"
    fun speed(label: String) = "Playback speed $label"

    /** Line 2 of a row whose length is known: the file's size, then how long it plays. */
    fun sizeWithDuration(size: String, durationMs: Long) = "$size · ${playTime(durationMs)}"
}

/**
 * One audio attachment, laid out as the file card ([FileTile]): Play/Pause in the icon slot, the
 * name on the first line, and on the second the file's size (with its length once known) or, while
 * it plays, the position, a compact seek bar and the duration. [state] is the app's player for this
 * file (an idle state for any other row); [onPlayPause] starts, pauses, resumes or replays it, and
 * [onSeek] moves it to a position in ms while it is playing or paused. [size] is the file's size as
 * the file card shows it.
 */
@Composable
fun AudioTile(
    name: String,
    size: String,
    state: AudioPlayback,
    onPlayPause: () -> Unit,
    onSeek: (Long) -> Unit,
    modifier: Modifier = Modifier,
    /** The next playback speed, offered while it plays or is paused. */
    onSpeed: (() -> Unit)? = null,
    /** A button that saves the file; null: none. */
    onSave: (() -> Unit)? = null,
    /** The file is being saved: the button spins and takes no second tap. */
    saving: Boolean = false,
    /** A download whose progress the row shows ([size] says the percent): Cancel in Save's place. */
    onCancelDownload: (() -> Unit)? = null,
) {
    val loading = state.phase == AudioPhase.Loading
    val playing = state.phase == AudioPhase.Playing
    val seeking = state.phase == AudioPhase.Playing || state.phase == AudioPhase.Paused
    val known = state.durationMs > 0 && !loading
    // The seek bar's touch area, in the card's coordinates: line 2 while it plays or pauses.
    var cardOrigin by remember { mutableStateOf(Offset.Zero) }
    var barBounds by remember { mutableStateOf(Rect.Zero) }
    val bar = Rect(
        barBounds.left - cardOrigin.x,
        barBounds.top - cardOrigin.y,
        barBounds.right - cardOrigin.x,
        barBounds.bottom - cardOrigin.y,
    )
    val thumbPx = with(LocalDensity.current) { Tokens.Icon.Md.toPx() }
    // The whole card is the play/pause button; the bar takes its own presses, so a tap meant for
    // either never does both.
    TileFrame(
        if (loading) {
            modifier
        } else {
            val label = if (playing) AudioText.pause(name) else AudioText.play(name)
            modifier
                .then(
                    if (seeking) {
                        Modifier
                            .onGloballyPositioned { cardOrigin = it.positionInRoot() }
                            .then(
                                AudioSeek(
                                    bar = bar,
                                    enabled = known,
                                    durationMs = state.durationMs,
                                    thumbPx = thumbPx,
                                    onSeek = onSeek,
                                ),
                            )
                    } else {
                        Modifier
                    },
                )
                .clickable(role = Role.Button, onClick = onPlayPause)
                .semantics { contentDescription = label }
        },
    ) {
        // The file card's icon slot, so the name lines up.
        if (loading) {
            Spinner(size = SpinnerSize.Md, label = AudioText.loading(name))
        } else {
            Box(Modifier.size(Tokens.Icon.Md), contentAlignment = Alignment.Center) {
                Icon(
                    if (playing) Icons.Pause else Icons.Play,
                    size = IconSize.Md,
                    colour = Kit.palette.textSecondary,
                )
            }
        }
        Column(Modifier.weight(1f)) {
            Text(displayName(name), variant = TextVariant.Body, truncate = true)
            val error = state.error
            when {
                error != null -> Text(error, variant = TextVariant.Small, tone = TextTone.Danger)
                state.phase == AudioPhase.Playing || state.phase == AudioPhase.Paused -> Row(
                    Modifier.height(IntrinsicSize.Min),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                ) {
                    Text(playTime(state.positionMs), variant = TextVariant.Small, tone = TextTone.Dim)
                    // The bar fills all of line 2; the card's gesture above handles its presses.
                    Slider(
                        label = AudioText.seek(name),
                        value = state.positionMs.coerceIn(0, state.durationMs.coerceAtLeast(0)).toFloat(),
                        onValueChange = { onSeek(it.toLong()) },
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxHeight()
                            .onGloballyPositioned { barBounds = it.boundsInRoot() },
                        max = state.durationMs.coerceAtLeast(1).toFloat(),
                        step = 1f,
                        formatValue = { playTime(it.toLong()) },
                        labelHidden = true,
                        compact = true,
                        enabled = known,
                        interactive = false,
                    )
                    Text(playTime(state.durationMs), variant = TextVariant.Small, tone = TextTone.Dim)
                }
                else -> Text(
                    if (known) AudioText.sizeWithDuration(size, state.durationMs) else size,
                    variant = TextVariant.Small,
                    tone = TextTone.Dim,
                )
            }
        }
        if (seeking && onSpeed != null && state.speedLabel.isNotEmpty()) {
            Button(
                state.speedLabel,
                onClick = onSpeed,
                variant = ButtonVariant.Text,
                size = ButtonSize.Sm,
                modifier = Modifier.semantics { contentDescription = AudioText.speed(state.speedLabel) },
            )
        }
        if (onCancelDownload != null) CancelDownloadButton(name, onCancelDownload) else onSave?.let { SaveButton(name, saving, it) }
    }
}

/**
 * The bar's press handling, on the card: Compose widens any pointer node smaller than its minimum
 * touch target, so the bar's own (18 dp) node would take presses meant for the name line above it.
 * The card is taller than that, and this node only claims presses inside [bar] (line 2's bar): those
 * seek, while the card's click toggles playback for every other press.
 */
private data class AudioSeek(
    val bar: Rect,
    val enabled: Boolean,
    val durationMs: Long,
    val thumbPx: Float,
    val onSeek: (Long) -> Unit,
) : ModifierNodeElement<AudioSeekNode>() {
    override fun create(): AudioSeekNode = AudioSeekNode(bar, enabled, durationMs, thumbPx, onSeek)

    override fun update(node: AudioSeekNode) {
        node.bar = bar
        node.enabled = enabled
        node.durationMs = durationMs
        node.thumbPx = thumbPx
        node.onSeek = onSeek
    }
}

private class AudioSeekNode(
    var bar: Rect,
    var enabled: Boolean,
    var durationMs: Long,
    var thumbPx: Float,
    var onSeek: (Long) -> Unit,
) : androidx.compose.ui.Modifier.Node(), PointerInputModifierNode {
    private var active: PointerId? = null

    private fun seek(x: Float) {
        val travel = (bar.width - thumbPx).coerceAtLeast(1f)
        val along = ((x - bar.left - thumbPx / 2f) / travel).coerceIn(0f, 1f)
        val max = durationMs.coerceAtLeast(1).toFloat()
        onSeek(sliderSnap(along * max, 0f, max, 1f).toLong())
    }

    override fun onPointerEvent(pointerEvent: PointerEvent, pass: PointerEventPass, bounds: IntSize) {
        if (!enabled) {
            active = null
            return
        }
        when (pass) {
            PointerEventPass.Initial -> {
                if (active != null) return
                val down = pointerEvent.changes.firstOrNull { it.pressed && !it.previousPressed } ?: return
                if (!bar.contains(down.position)) return
                active = down.id
                // The bar owns this press: the card's click must not also fire.
                down.consume()
            }
            PointerEventPass.Main -> {
                val id = active ?: return
                val change = pointerEvent.changes.firstOrNull { it.id == id } ?: return
                when {
                    !change.pressed -> active = null
                    !change.previousPressed -> seek(change.position.x)
                    change.position != change.previousPosition -> {
                        change.consume()
                        seek(change.position.x)
                    }
                }
            }
            else -> Unit
        }
    }

    override fun onCancelPointerInput() {
        active = null
    }
}
