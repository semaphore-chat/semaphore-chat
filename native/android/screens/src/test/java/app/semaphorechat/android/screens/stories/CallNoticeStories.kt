// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.WindowInsets
import app.semaphorechat.android.kit.voice.CallBar
import app.semaphorechat.android.screens.TopChromeLayout
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.CallEndedModel
import app.semaphorechat.android.screens.CallEndedNotice
import app.semaphorechat.android.screens.CallNoticeModel
import app.semaphorechat.android.screens.JoinMode
import app.semaphorechat.android.screens.PrejoinPerson
import app.semaphorechat.android.screens.PrejoinContent
import app.semaphorechat.android.screens.PrejoinModel
import app.semaphorechat.android.screens.JoinFailureAlert
import app.semaphorechat.android.screens.JoinFailureNotice
import app.semaphorechat.android.screens.ReplayNoticeItem
import app.semaphorechat.android.screens.ReplayNotices
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density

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

@Composable
private fun Ended(severity: AlertSeverity, title: String, message: String, retry: Boolean = false) {
    Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
        CallEndedNotice(CallEndedModel("Lounge", CallNoticeModel(severity, title, message, retry)), none, none)
    }
}

private fun failed(title: String, message: String, retry: Boolean = true) =
    JoinFailureNotice(CallNoticeModel(AlertSeverity.Danger, title, message, retry))

private val MEDIA_UNREACHABLE = failed(
    "Can't connect to voice",
    "Can't reach the voice server's media ports. Your network may be blocking UDP: try another network, or ask your admin to check the TURN fallback.",
)

private val SERVER_UNREACHABLE = failed(
    "Can't reach the voice server",
    "Check your internet connection. If it's working, the voice server may be down or blocked: ask your admin.",
)

private const val LONG_NAME = "A person with a very long display name that cannot fit on one line"

/** The card as the app places it: under the call bar, above the page. */
@Composable
private fun Replay(vararg names: String, keyboard: Boolean = false) {
    val items = names.map { ReplayNoticeItem(it, "$it's replay includes voices") }
    TopChromeLayout(
        chrome = {},
        bar = { CallBar("Lounge", "Connected", muted = false, deafened = false, onMute = none, onDeafen = none, onLeave = none, onResume = none) },
        notice = { short -> ReplayNotices(items, "Replay includes voices: " + names.joinToString(), none, {}, short = short) },
        keyboard = if (keyboard) WindowInsets(bottom = 300.dp) else WindowInsets(0),
        insets = WindowInsets(bottom = if (keyboard) 300.dp else 0.dp),
    ) {
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) { Text("The page under the call bar") }
    }
}

/** Android's largest font size. */
@Composable
private fun LargestFont(content: @Composable () -> Unit) {
    val density = LocalDensity.current
    CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale = 2f), content = content)
}

val CALL_NOTICE_STORIES: List<Story> = listOf(
    Story("screen-voice-replay-notice") { Replay("Mike") },
    Story("screen-voice-replay-notice-two") { Replay("Mike", LONG_NAME) },
    Story("screen-voice-replay-notice-large-font") { LargestFont { Replay("Mike", LONG_NAME) } },
    Story("screen-voice-replay-notice-keyboard") { Replay("Mike", LONG_NAME, keyboard = true) },
    Story("screen-voice-replay-notice-keyboard-large-font") { LargestFont { Replay("Mike", LONG_NAME, keyboard = true) } },
    Story("screen-voice-prejoin-replay") {
        Prejoin(
            PrejoinModel(
                "Lounge",
                listOf(
                    PrejoinPerson("u-1", "Priya Raman", deafened = true, replay = "Priya Raman's replay includes voices"),
                    PrejoinPerson("u-4", LONG_NAME, replay = "$LONG_NAME's replay includes voices"),
                ),
                JoinMode.Full,
            ),
        )
    },
    Story("screen-voice-prejoin") {
        Prejoin(PrejoinModel("Lounge", PEOPLE, JoinMode.Full))
    },
    Story("screen-voice-prejoin-marks") {
        Prejoin(
            PrejoinModel(
                "Lounge",
                listOf(
                    PrejoinPerson("u-4", "A person with a very long display name that cannot fit on one line", deafened = true, serverMuted = true, you = true),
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
    Story("screen-voice-prejoin-elsewhere-server") {
        Prejoin(
            PrejoinModel("Lounge", PEOPLE, JoinMode.Full, elsewhereServer = "You're in a call on moss.social. Joining moves you here."),
        )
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
        Ended(AlertSeverity.Danger, "Lost connection to voice and could not reconnect", "Check your connection, then try again.", retry = true)
    },
    Story("screen-voice-ended") {
        Ended(AlertSeverity.Info, "You joined from another device", "Voice moved to the device you joined from last.")
    },
    Story("screen-voice-ended-removed") {
        Ended(AlertSeverity.Warning, "You were removed from the voice channel", "A moderator removed you, or your access to the channel changed.")
    },
    Story("screen-voice-join-failed") {
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
            JoinFailureAlert(MEDIA_UNREACHABLE, none, none, none)
        }
    },
    Story("screen-voice-join-failed-not-allowed") {
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
            JoinFailureAlert(failed("You can't join this voice channel", "You don't have permission to connect here. Ask a moderator if you think you should.", retry = false), none, none, none)
        }
    },
    Story("screen-voice-join-failed-unclassified") {
        Box(Modifier.fillMaxSize().padding(Tokens.Space.Md)) {
            JoinFailureAlert(failed("Couldn't join voice", "Couldn't start the call service."), none, none, none)
        }
    },
    Story("screen-voice-prejoin-join-failed") {
        Box(Modifier.fillMaxSize()) {
            Column(Modifier.padding(Tokens.Space.Lg)) { Text("The community under the sheet") }
            Sheet(open = true, onClose = none, title = "Lounge") {
                JoinFailureAlert(SERVER_UNREACHABLE, none, none, none)
                PrejoinContent(PrejoinModel("Lounge", PEOPLE, JoinMode.Full), onJoin = {})
            }
        }
    },
)
