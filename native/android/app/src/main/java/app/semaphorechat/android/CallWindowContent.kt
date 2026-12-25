// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import app.semaphorechat.android.kit.UiEffect
import app.semaphorechat.android.kit.voice.CallTile
import app.semaphorechat.android.kit.voice.CallWindowTile
import app.semaphorechat.android.kit.voice.VideoTileRequest
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.ControlAction
import app.semaphorechat.android.screens.ControlState
import app.semaphorechat.android.screens.VoiceCallModel
import app.semaphorechat.android.screens.VoiceCallText
import app.semaphorechat.android.screens.windowPicture
import kotlinx.coroutines.delay

/** How long someone else must have spoken to become the window's last speaker. */
private const val SPEAKER_HOLD_MS = 1_500L

/** How long a new shape must hold before Android is told. */
private const val SHAPE_HOLD_MS = 500L

/** Feeds [window] from the call, and returns who spoke last: someone else, after [SPEAKER_HOLD_MS]. */
@Composable
internal fun callWindowFeed(window: CallWindow, call: VoiceCallModel?): String? {
    var lastSpeaker by remember { mutableStateOf<String?>(null) }
    val others = call?.participants?.filter { !it.self && it.speaking }.orEmpty()
    // The one already chosen keeps it while they talk, so two voices don't swap the picture.
    val candidate = (others.firstOrNull { it.id == lastSpeaker } ?: others.firstOrNull())?.id
    UiEffect(candidate) {
        if (candidate == null || candidate == lastSpeaker) return@UiEffect
        delay(SPEAKER_HOLD_MS)
        lastSpeaker = candidate
    }
    UiEffect(window, call) { window.call(call) }
    UiEffect(window, lastSpeaker) { window.lastSpeaker(lastSpeaker) }
    val tile = call?.let { windowPicture(it.participants, window.page?.large, lastSpeaker) }
    val size = tile?.let { if (it is CallTile.Screen) it.person.screenVideo?.size else it.person.video?.size }
    val latest by rememberUpdatedState(size)
    UiEffect(window, size) {
        // Unknown (no frame yet) keeps the shape there is.
        if (size == null) return@UiEffect
        delay(SHAPE_HOLD_MS)
        window.shape(latest)
    }
    return lastSpeaker
}

/** The window's own content: one picture, or an avatar with the call's state. */
@Composable
internal fun CallWindowContent(
    window: CallWindow,
    call: VoiceCallModel,
    lastSpeaker: String?,
    onDemands: (List<VideoTileRequest>) -> Unit,
) {
    val tile = windowPicture(call.participants, window.page?.large, lastSpeaker)
    val fallback = call.participants.firstOrNull { it.id == lastSpeaker } ?: call.participants.firstOrNull { !it.self }
    val line = when {
        call.onHold -> "On hold"
        // Short: the window is as narrow as 108 dp, and the call page has the rest.
        call.status == CallStatus.Reconnecting -> VoiceCallText.RECONNECTING
        else -> null
    }
    val mic = call.controls.mic
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val width = constraints.maxWidth
        val height = constraints.maxHeight
        val track = when (tile) {
            is CallTile.Screen -> tile.person.screenTrack
            is CallTile.Person -> tile.person.cameraTrack
            null -> null
        }
        UiEffect(track, width, height) {
            onDemands(listOfNotNull(track?.let { VideoTileRequest(it, width, height, focused = false) }))
        }
        CallWindowTile(
            tile = tile,
            fallback = fallback,
            line = line,
            micOff = mic.action != ControlAction.TurnOff || mic.state == ControlState.Failed,
            name = call.roomName.takeIf { tile == null && fallback == null },
        )
    }
}
