// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens.stories

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.PrivateText
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.CodeSignInActions
import app.semaphorechat.android.screens.CodeSignInScreen
import app.semaphorechat.android.screens.CodeSignInScreenState
import app.semaphorechat.android.screens.ConnectScreen
import app.semaphorechat.android.screens.ConnectState
import app.semaphorechat.android.screens.ScanEntry
import app.semaphorechat.android.screens.ScanProblem
import app.semaphorechat.android.screens.ScanProblemText
import app.semaphorechat.android.screens.ConnectText
import app.semaphorechat.android.screens.ServerSummary
import app.semaphorechat.android.screens.SignInScreen
import app.semaphorechat.android.screens.SignInState
import app.semaphorechat.android.screens.SignInText

// The words are core's in the app; stories have no core to ask.
private const val TYPE_TITLE = "Type the code"
private const val TYPE_BODY = "Enter the code from your computer."
private const val SERVER = "chat.lumen.studio"
private const val LONG_SERVER = "a-very-long-subdomain.of-a-long-domain.example.com:8443"

private val typing = CodeSignInScreenState.Typing(TYPE_TITLE, TYPE_BODY, PrivateText(""))
private val typed = typing.copy(letters = PrivateText("KXRT-WMPB"))
private val wrong = typed.copy(error = "That isn't a Semaphore Chat code.")

private fun question(server: String, insecure: Boolean) = CodeSignInScreenState.Question(
    "Sign in to $server?",
    if (insecure) "This server's address isn't secure." else "You opened a sign-in code from another app. This signs you in to the account of whoever made the code.",
    insecure = insecure,
    confirm = if (insecure) ConnectText.CONTINUE else SignInText.SIGN_IN,
)

private fun waiting(server: String = SERVER, alert: String? = null) = CodeSignInScreenState.Waiting(
    "Now approve on your computer",
    "Your computer should show the same number.",
    PrivateText("482 913"),
    server,
    alert,
)

private val refused = CodeSignInScreenState.Failed(
    "The sign-in was refused on your computer.",
    "Server: $SERVER",
    retry = TYPE_TITLE,
    password = "Use a password",
)
private val used = CodeSignInScreenState.Failed(
    "This code was already used. If that wasn't you, don't approve it on your computer.",
    "Server: $SERVER",
    retry = TYPE_TITLE,
)
private val off = CodeSignInScreenState.Failed(
    "This server doesn't allow signing in with a code.",
    "Server: $SERVER",
    password = "Use a password",
)
private val unusable = CodeSignInScreenState.Failed(
    "That isn't a Semaphore Chat server",
    "Something answered at that address, but not Semaphore Chat. Check the address.\nServer: $LONG_SERVER",
)

private fun screen(state: CodeSignInScreenState) = @Composable { CodeSignInScreen(state, CodeSignInActions()) }

/** [content] with Android's largest text, 200%. */
private fun large(content: @Composable () -> Unit) = @Composable {
    CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, 2f), content = content)
}

private val scanning = CodeSignInScreenState.Scanning(
    "Scan a code",
    "Point your phone at the code on your computer.",
    TYPE_TITLE,
)

private fun noCamera(problem: ScanProblem, message: String) = scanning.copy(problem = ScanProblemText(problem, message))

private val denied = noCamera(ScanProblem.Denied, "Semaphore Chat needs the camera to scan. You can type the code instead.")
private val busy = noCamera(ScanProblem.Busy, "You can't scan during a call. You can type the code instead.")
private val broken = noCamera(ScanProblem.Failed, "The camera didn't start. You can type the code instead.")

private val SCAN = ScanEntry("Scan a code", "Signed in on a computer? Open Settings, then Sessions there.") {}

private fun connect(state: ConnectState) = @Composable { ConnectScreen(state, {}, {}, {}, {}, {}, scan = SCAN) }

private val SIGN_IN = SignInState(
    ServerSummary("https://$SERVER", "Lumen Studio", canRegister = true, passwordReset = true, codeLabel = TYPE_TITLE),
)

private fun signIn() = @Composable { SignInScreen(SIGN_IN, {}, {}, {}, {}, {}, {}, scan = SCAN) }

private const val TYPE_FIRST = "To type the code, first enter your server's address."

/** Signing in with a code: `screen-code-<state>`. */
val CODE_SIGN_IN_STORIES: List<Story> = listOf(
    Story("screen-code-sign-in-button", ALL_STORY_SIZES, signIn()),
    Story("screen-code-connect-button", ALL_STORY_SIZES, connect(ConnectState())),
    Story("screen-code-connect-type-first", connect(ConnectState(typeFirst = TYPE_FIRST))),
    Story("screen-code-connect-type-first-large-text", large(connect(ConnectState(typeFirst = TYPE_FIRST)))),
    Story("screen-code-connect-button-large-text", large(connect(ConnectState()))),
    Story("screen-code-scanning", ALL_STORY_SIZES, screen(scanning)),
    Story("screen-code-scanning-not-ours", screen(scanning.copy(hint = "That isn't a Semaphore Chat code."))),
    Story("screen-code-scanning-large-text", large(screen(scanning))),
    Story("screen-code-scan-denied", ALL_STORY_SIZES, screen(denied)),
    Story("screen-code-scan-denied-large-text", large(screen(denied))),
    Story("screen-code-scan-busy", screen(busy)),
    Story("screen-code-scan-failed", screen(broken)),
    Story("screen-code-typing", screen(typing)),
    Story("screen-code-typed", ALL_STORY_SIZES, screen(typed)),
    Story("screen-code-typed-wrong", screen(wrong)),
    Story("screen-code-pasted-wrong", screen(typing.copy(error = "That isn't a Semaphore Chat code."))),
    Story("screen-code-question", ALL_STORY_SIZES, screen(question(SERVER, insecure = false))),
    Story("screen-code-question-insecure", screen(question("http://192.168.1.20:3000", insecure = true))),
    Story("screen-code-connecting", screen(CodeSignInScreenState.Progress("Connecting to $SERVER"))),
    Story(
        "screen-code-connecting-unreachable",
        screen(CodeSignInScreenState.Progress("Connecting to $LONG_SERVER", "Can't reach $LONG_SERVER. Trying again.")),
    ),
    Story("screen-code-waiting", ALL_STORY_SIZES, screen(waiting())),
    Story("screen-code-waiting-unreachable", screen(waiting(LONG_SERVER, "Can't reach $LONG_SERVER. Trying again."))),
    Story("screen-code-refused", ALL_STORY_SIZES, screen(refused)),
    Story("screen-code-used", screen(used)),
    Story("screen-code-off", screen(off)),
    Story("screen-code-unusable", screen(unusable)),
    Story("screen-code-typed-large-text", ALL_STORY_SIZES, large(screen(typed))),
    Story("screen-code-question-large-text", large(screen(question(LONG_SERVER, insecure = false)))),
    Story("screen-code-waiting-large-text", ALL_STORY_SIZES, large(screen(waiting()))),
    Story("screen-code-refused-large-text", large(screen(refused))),
    Story("screen-code-waiting-320-large-text", large { Box(Modifier.width(320.dp)) { screen(waiting())() } }),
)
