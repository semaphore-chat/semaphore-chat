// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import app.semaphorechat.android.kit.AvatarImages
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.LocalAvatarImages
import app.semaphorechat.android.kit.UiEffect
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.voice.LocalPicturesOff
import app.semaphorechat.android.screens.VoiceCallModel
import app.semaphorechat.android.telecom.Answers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.StateFlow

/**
 * How long the old renderers stay after the window opens or closes: LiveKit looks at a view's size
 * and visibility 2 s after a layout change, so dropping one at once would pause the stream.
 */
private const val OVERLAP_MS = 3_000L

/** How long the call must be gone before the window closes: a move to another call has a gap. */
private const val CALL_GONE_MS = 1_000L

/**
 * The app, or the call's small window over it. In the window [app] stays composed at its last size
 * and undrawn ([FrozenWhile]), and one picture is drawn instead; the window closes when the call
 * is over.
 */
@Composable
internal fun InWindow(
    window: CallWindow,
    calls: StateFlow<VoiceCallModel?>,
    /** The model's answer that waits to be joined, else null. */
    answers: StateFlow<Any?>,
    demands: TileDemands,
    avatars: AvatarImages,
    app: @Composable (inWindow: Boolean, demands: TileDemands) -> Unit,
) {
    val active by window.active.collectOnMain()
    val call by calls.collectOnMain()
    val answer by answers.collectOnMain()
    val telecomAnswer by Answers.answer.collectOnMain()
    val lastSpeaker = callWindowFeed(window, call)

    var pagePicturesOff by remember { mutableStateOf(false) }
    var windowKept by remember { mutableStateOf(false) }
    UiEffect(active) {
        if (active) {
            windowKept = true
            delay(OVERLAP_MS)
            pagePicturesOff = true
        } else {
            pagePicturesOff = false
            demands.window(null)
            delay(OVERLAP_MS)
            windowKept = false
        }
    }
    CloseWhenOver(active && call == null && answer == null && telecomAnswer == null, window::close)

    Box {
        FrozenWhile(active) {
            CompositionLocalProvider(LocalPicturesOff provides (active && pagePicturesOff)) {
                KitRoot {
                    CompositionLocalProvider(LocalAvatarImages provides avatars) { app(active, demands) }
                }
            }
        }
        val shown = call
        if (shown != null && (active || windowKept)) {
            // Kept, not drawn, for a moment after the window closed.
            KitRoot(
                Modifier.layout { measurable, constraints ->
                    val placeable = measurable.measure(constraints)
                    layout(placeable.width, placeable.height) { if (active) placeable.place(0, 0) }
                },
            ) {
                CompositionLocalProvider(LocalAvatarImages provides avatars) {
                    CallWindowContent(window, shown, lastSpeaker) { if (active) demands.window(it) }
                }
            }
        }
    }
}

/** [close]s the window once [over] (no call and none being answered) has held for a moment. */
@Composable
internal fun CloseWhenOver(over: Boolean, close: () -> Unit) {
    UiEffect(over) {
        if (!over) return@UiEffect
        delay(CALL_GONE_MS)
        close()
    }
}

/**
 * [join]s the answer that waits, at full size only: the small window can't open the permission
 * dialog a join may need. Coming back from the window joins it.
 */
@Composable
internal fun <T : Any> AnswerEffect(answer: T?, inWindow: Boolean, join: (T) -> Unit) {
    LaunchedEffect(answer, inWindow) {
        if (inWindow) return@LaunchedEffect
        join(answer ?: return@LaunchedEffect)
    }
}
