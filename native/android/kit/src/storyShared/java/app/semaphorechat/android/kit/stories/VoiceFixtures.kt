// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import app.semaphorechat.android.kit.voice.CallQuality
import app.semaphorechat.android.kit.voice.VoiceParticipant

private val VOICE_NAMES = listOf(
    "Priya Raman", "Sam Okafor", "Noor Haddad", "Ivan Petrov", "Mae Lindqvist", "Tomas Weber",
    "Aiko Tanaka", "Lucas Silva", "Zoe Adler", "Omar Farouk", "Hana Kim", "Ben Carter", "Ines Duarte",
)

/** [count] people: the first is you, the third speaks, the fourth is muted, the fifth deafened. */
fun voiceRoom(count: Int): List<VoiceParticipant> = (0 until count).map { i ->
    VoiceParticipant(
        id = "u-$i",
        name = VOICE_NAMES[i % VOICE_NAMES.size],
        self = i == 0,
        speaking = i == 2,
        muted = i == 3 || i == 4,
        deafened = i == 4,
        serverMuted = i == 5,
        // A measured, healthy connection: the header's bars show it, the tiles don't.
        quality = CallQuality.Good,
    )
}
