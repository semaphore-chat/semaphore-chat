// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import app.semaphorechat.android.kit.voice.CallTile
import app.semaphorechat.android.kit.voice.StreamKind
import app.semaphorechat.android.kit.voice.live

/** A stream of the call by whose it is and which. */
data class LargeStream(val personId: String, val kind: StreamKind)

/**
 * Which stream of the call is shown large. The app keeps one per call outside the call page, so it
 * is there again after a visit to another page; [large] is what anything else showing that stream
 * reads. Snapshot state: a composable reading it follows it.
 */
@Stable
class CallFocus(large: LargeStream? = null, awaiting: Boolean = false, lastShare: String? = null) {
    var large: LargeStream? by mutableStateOf(large)
        internal set

    /** A camera whose Watch was just asked for: not ended, only not watched yet. */
    internal var awaiting by mutableStateOf(awaiting)

    /** The share last shown large, until the grid is back: a camera in between doesn't forget it. */
    internal var lastShare by mutableStateOf(lastShare)

    /** Shows [stream] large. */
    fun show(stream: LargeStream) {
        large = stream
    }

    /** Back to every tile. */
    fun toGrid() {
        large = null
        lastShare = null
    }

    /** The large stream's tile while there is still a stream to show. */
    internal fun tile(model: VoiceCallModel): CallTile? {
        val stream = large ?: return null
        val person = model.participants.firstOrNull { it.id == stream.personId } ?: return null
        return when (stream.kind) {
            StreamKind.Screen -> CallTile.Screen(person).takeIf { person.live }
            StreamKind.Camera -> CallTile.Person(person)
                .takeIf { person.cameraTrack != null && (person.self || person.cameraWatched || awaiting) }
        }
    }

    /**
     * Lets go of a stream that ended (or whose person left), so the same person sharing again
     * opens in the grid; a call that ended (null or disconnected [model]) lets go too. Only while
     * connected otherwise: a full rejoin lists nobody for a moment, and the watch outlives it.
     */
    fun forgetIfGone(model: VoiceCallModel?) {
        val over = model == null || model.status == CallStatus.Disconnected
        if (over || (model != null && model.status == CallStatus.Connected && tile(model) == null)) toGrid()
    }
}

/** A focus kept by the page alone, for a story or a test that opens on a stream. */
@Composable
internal fun rememberCallFocus(share: String?, camera: String?): CallFocus = rememberSaveable(
    saver = listSaver(
        save = { listOf(it.large?.personId.orEmpty(), it.large?.kind?.name.orEmpty(), it.awaiting.toString(), it.lastShare.orEmpty()) },
        restore = { (id, kind, awaiting, last) ->
            CallFocus(
                large = if (id.isEmpty()) null else LargeStream(id, StreamKind.valueOf(kind)),
                awaiting = awaiting.toBoolean(),
                lastShare = last.ifEmpty { null },
            )
        },
    ),
) {
    CallFocus(
        large = camera?.let { LargeStream(it, StreamKind.Camera) } ?: share?.let { LargeStream(it, StreamKind.Screen) },
        lastShare = share.takeIf { camera == null },
    )
}
