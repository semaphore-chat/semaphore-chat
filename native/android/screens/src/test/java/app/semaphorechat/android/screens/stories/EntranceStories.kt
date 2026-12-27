// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.kit.stories.LargeText
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.CallSound
import app.semaphorechat.android.screens.EntranceSoundModel
import app.semaphorechat.android.screens.EntranceSoundSheet
import app.semaphorechat.android.screens.EntranceSoundState
import app.semaphorechat.android.screens.SoundText
import app.semaphorechat.android.screens.TEST_ENTRANCE_WORDS

private val ENTRANCE_SOUNDS = listOf(
    CallSound("s1", "Airhorn", "\uD83D\uDCEF"),
    CallSound("s2", "Rimshot", "\uD83E\uDD41"),
    CallSound("s3", "Sad trombone"),
)

private const val NOTE = "Plays for everyone when you join a voice channel in Lumen Studio. Up to 6 seconds."

private val READY = EntranceSoundModel(TEST_ENTRANCE_WORDS, EntranceSoundState.Ready, NOTE, ENTRANCE_SOUNDS, selected = "s1")

@Composable
private fun Entrance(model: EntranceSoundModel) {
    Box(Modifier.fillMaxSize()) {
        Text("The community under the sheet", modifier = Modifier.padding(Tokens.Space.Lg))
        EntranceSoundSheet(model, onPick = {}, onPreview = {}, onRetry = {}, onClose = {})
    }
}

/** The "Entrance sound" sheet in every state. */
val ENTRANCE_STORIES: List<Story> = listOf(
    Story("screen-entrance-sound-loading") { Entrance(EntranceSoundModel(TEST_ENTRANCE_WORDS)) },
    Story("screen-entrance-sound-failed") { Entrance(EntranceSoundModel(TEST_ENTRANCE_WORDS, EntranceSoundState.Failed)) },
    Story("screen-entrance-sound-old-server") { Entrance(EntranceSoundModel(TEST_ENTRANCE_WORDS, EntranceSoundState.OldServer)) },
    Story("screen-entrance-sound-none") { Entrance(READY.copy(selected = null)) },
    Story("screen-entrance-sound-picked", ALL_STORY_SIZES) { Entrance(READY) },
    Story("screen-entrance-sound-playing") { Entrance(READY.copy(playing = true)) },
    Story("screen-entrance-sound-in-call") { Entrance(READY.copy(previewError = SoundText.IN_CALL)) },
    Story("screen-entrance-sound-long-names") {
        val long = CallSound("s9", "The longest sound name anyone has ever typed into this soundboard", "\uD83D\uDD14")
        Entrance(
            READY.copy(
                note = "Plays for everyone when you join a voice channel in The Extremely Long Community Name That Never Ends, Really. Up to 6 seconds.",
                sounds = listOf(long),
                selected = "s9",
            ),
        )
    },
    Story("screen-entrance-sound-large-text") { LargeText { Entrance(READY) } },
    Story("screen-entrance-sound-empty") {
        Entrance(READY.copy(state = EntranceSoundState.NoSounds, sounds = emptyList(), selected = null))
    },
    Story("screen-entrance-sound-no-right") {
        Entrance(READY.copy(state = EntranceSoundState.NoRight, sounds = emptyList(), selected = null))
    },
    Story("screen-entrance-sound-no-right-picked") {
        Entrance(READY.copy(state = EntranceSoundState.NoRight, sounds = emptyList(), selected = "s1"))
    },
    Story("screen-entrance-sound-deleted") { Entrance(READY.copy(state = EntranceSoundState.Deleted, selected = null)) },
    Story("screen-entrance-sound-save-failed") { Entrance(READY.copy(saveFailed = true)) },
)
