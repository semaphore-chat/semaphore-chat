// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.CallEndedModel
import app.semaphorechat.android.screens.CallEndedNotice
import app.semaphorechat.android.screens.JoinMode
import app.semaphorechat.android.screens.PrejoinPerson
import app.semaphorechat.android.screens.PrejoinContent
import app.semaphorechat.android.screens.PrejoinModel
import app.semaphorechat.android.screens.JoinFailureAlert
import app.semaphorechat.android.screens.JoinFailureKind
import app.semaphorechat.android.screens.JoinFailureNotice

private val none: () -> Unit = {}

private val PEOPLE = listOf(
    PrejoinPerson("u-1", "Priya Raman"),
    PrejoinPerson("u-2", "Sam Okafor"),
    PrejoinPerson("u-3", "Noor Haddad"),
)

@Composable
private fun Prejoin(model: PrejoinModel) {
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.padding(Tokens.Space.Lg)) { Text("The community under the sheet") }
        Sheet(open = true, onClose = none, title = model.roomName) { PrejoinContent(model, onJoin = {}) }
    }
}

val CALL_NOTICE_STORIES: List<Story> = listOf(
    Story("screen-voice-prejoin") {
        Prejoin(PrejoinModel("Lounge", PEOPLE, JoinMode.Full))
    },
    Story("screen-voice-prejoin-marks") {
        Prejoin(
            PrejoinModel(
                "Lounge",
                listOf(
                    PrejoinPerson("u-4", "A person with a very long display name that cannot fit on one line", deafened = true, serverMuted = true),
                    PrejoinPerson("u-1", "Priya Raman", deafened = true),
                    PrejoinPerson("u-2", "Sam Okafor", serverMuted = true),
                    PrejoinPerson("u-3", "Noor Haddad"),
                ),
                JoinMode.Full,
            ),
        )
    },
    Story("screen-voice-prejoin-empty") {
        Prejoin(PrejoinModel("Standup", emptyList(), JoinMode.Full))
    },
    Story("screen-voice-prejoin-elsewhere") {
        Prejoin(PrejoinModel("Lounge", PEOPLE, JoinMode.Full, elsewhere = "Gaming"))
    },
    Story("screen-voice-prejoin-mic-denied") {
        Prejoin(PrejoinModel("Lounge", PEOPLE, JoinMode.Full, micDenied = true, elsewhere = "Gaming"))
    },
    Story("screen-voice-prejoin-timed-out") {
        Prejoin(PrejoinModel("Lounge", PEOPLE, JoinMode.ListenOnly, timedOutUntil = "6:12 PM"))
    },
    Story("screen-voice-prejoin-no-permission") {
        Prejoin(PrejoinModel("Leads only", PEOPLE, JoinMode.None))
    },
    Story("screen-voice-prejoin-joining") {
        Prejoin(PrejoinModel("Lounge", PEOPLE, JoinMode.Full, joiningMuted = false))
    },
    Story("screen-voice-prejoin-many") {
        Prejoin(PrejoinModel("A voice room with a name too long to fit on a phone", (1..14).map { PrejoinPerson("u-$it", if (it % 3 == 0) "A person with a very long display name indeed" else "Person $it") }, JoinMode.Full))
    },
    Story("screen-voice-ended-retry") {
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) { CallEndedNotice(CallEndedModel("Lounge", whileReconnecting = true), none, none) }
    },
    Story("screen-voice-ended") {
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) { CallEndedNotice(CallEndedModel("Lounge", whileReconnecting = false), none, none) }
    },
    Story("screen-voice-join-failed") {
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
            JoinFailureAlert(JoinFailureNotice(JoinFailureKind.MediaUnreachable, "raw"), none, none, none)
        }
    },
    Story("screen-voice-join-failed-not-allowed") {
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
            JoinFailureAlert(JoinFailureNotice(JoinFailureKind.Permission, "raw"), none, none, none)
        }
    },
    Story("screen-voice-join-failed-unclassified") {
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
            JoinFailureAlert(JoinFailureNotice(null, "Couldn't start the call service."), none, none, none)
        }
    },
    Story("screen-voice-prejoin-join-failed") {
        Box(Modifier.fillMaxSize()) {
            Column(Modifier.padding(Tokens.Space.Lg)) { Text("The community under the sheet") }
            Sheet(open = true, onClose = none, title = "Lounge") {
                JoinFailureAlert(JoinFailureNotice(JoinFailureKind.ServerUnreachable, "raw"), none, none, none)
                PrejoinContent(PrejoinModel("Lounge", PEOPLE, JoinMode.Full), onJoin = {})
            }
        }
    },
)
