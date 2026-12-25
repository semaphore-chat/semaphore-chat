// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.voiceRoom
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.screens.CallModeration
import app.semaphorechat.android.screens.ParticipantSheetState
import app.semaphorechat.android.screens.RemovalState
import app.semaphorechat.android.screens.removeError
import app.semaphorechat.android.screens.serverMuteError

/** A call with the options sheet open on [id], as a moderator when [moderator]. */
private fun sheetOn(
    people: List<VoiceParticipant>,
    id: String,
    moderator: Boolean = false,
    state: ParticipantSheetState = ParticipantSheetState(id),
) = call(people = people).copy(
    moderation = if (moderator) CallModeration(canServerMute = true, canRemove = true) else CallModeration(),
    sheet = state,
)

val CALL_SHEET_STORIES: List<Story> = listOf(
    Story("screen-voice-sheet-watch") {
        Call(sheetOn(unwatched(CLEAN(3), cameras = setOf(1), share = 1), "u-1"))
    },
    Story("screen-voice-sheet-stop-watching") {
        val people = unwatched(CLEAN(3), cameras = setOf(1), share = 1).map {
            if (it.id == "u-1") it.copy(cameraWatched = true, screenWatched = true, shareAudio = true) else it
        }
        Call(sheetOn(people, "u-1"))
    },
    // Someone's options in the call (ParticipantSheet): member and moderator views.
    Story("screen-voice-sheet-member") { Call(sheetOn(CLEAN(4), "u-1")) },
    Story("screen-voice-sheet-member-stream") {
        val people = sharing(CLEAN(3), 1).map { if (it.id == "u-1") it.copy(shareAudio = true, volumePercent = 150, streamVolumePercent = 60) else it }
        Call(sheetOn(people, "u-1"))
    },
    Story("screen-voice-sheet-soundboard-muted") {
        val people = CLEAN(4).map { if (it.id == "u-1") it.copy(soundboardMuted = true) else it }
        Call(sheetOn(people, "u-1"))
    },
    Story("screen-voice-sheet-muted-for-me") {
        val people = CLEAN(3).map { if (it.id == "u-2") it.copy(volumePercent = 0, speaking = true) else it }
        Call(sheetOn(people, "u-2"))
    },
    Story("screen-voice-sheet-self") { Call(sheetOn(CLEAN(3), "u-0", moderator = true)) },
    Story("screen-voice-sheet-moderator") { Call(sheetOn(CLEAN(4), "u-1", moderator = true)) },
    Story("screen-voice-sheet-moderator-outranked") {
        val people = CLEAN(3).map { if (it.id == "u-1") it.copy(mayModerate = false) else it }
        Call(sheetOn(people, "u-1", moderator = true))
    },
    Story("screen-voice-sheet-moderator-server-muted") {
        val people = voiceRoom(6).map { if (it.id == "u-5") it.copy(shareAudio = false) else it }
        Call(sheetOn(people, "u-5", moderator = true))
    },
    Story("screen-voice-sheet-mute-failed") {
        Call(sheetOn(CLEAN(3), "u-1", moderator = true, state = ParticipantSheetState("u-1", muteError = serverMuteError("Sam Okafor", true))))
    },
    Story("screen-voice-sheet-remove-confirm") {
        Call(sheetOn(CLEAN(3), "u-1", moderator = true, state = ParticipantSheetState("u-1", removal = RemovalState())))
    },
    Story("screen-voice-sheet-remove-failed") {
        Call(
            sheetOn(
                CLEAN(3),
                "u-1",
                moderator = true,
                state = ParticipantSheetState("u-1", removal = RemovalState(error = removeError("Sam Okafor"))),
            ),
        )
    },
    Story("screen-voice-sheet-long-name") {
        val long = "An extraordinarily long display name that will not fit on one line"
        val people = sharing(CLEAN(2), 1).map { if (it.id == "u-1") it.copy(name = long, shareAudio = true, muted = true, deafened = true) else it }
        Call(sheetOn(people, "u-1", moderator = true))
    },
)
