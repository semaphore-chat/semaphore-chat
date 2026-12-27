// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.screens.ConnectText
import app.semaphorechat.android.screens.SignInText

/**
 * Signing in through the real screens, shared by the device tests: the server URL, the HTTPS
 * notice when the URL is plain http, the sign-in form, then the first community (or the screen
 * the caller names).
 *
 * Every step waits for its screen instead of assuming the one before finished composing: on the
 * CI emulator a step that is fast on a developer's machine can take seconds.
 */
@OptIn(ExperimentalTestApi::class)
object DeviceSignIn {
    /**
     * The CI emulator is slower than a developer's machine (and shares its host): what fits in
     * 30 s locally gets 60 s there. native/scripts/android-device-test.sh passes -e ci, from CI.
     */
    val timeoutMs: Long =
        if (InstrumentationRegistry.getArguments().getString("ci") == "true") 60_000 else 30_000

    /** The community the fake server's showcase scenario signs in to. */
    const val FIRST_COMMUNITY = "Couch Co-op"

    fun signIn(
        compose: ComposeTestRule,
        server: String,
        user: String = "me",
        password: String = "pw",
        target: SemanticsMatcher = hasText(FIRST_COMMUNITY),
    ) {
        DeviceUi.waitUntilAtLeastOneExists(compose, hasSetTextAction(), timeoutMs)
        compose.onNode(hasSetTextAction()).performTextInput(server)
        // A full URL typed into the field leaves the scheme in the selector and the host here.
        val host = server.removePrefix("http://").removePrefix("https://").trimEnd('/')
        waitFor(compose, "the typed server address in the field", hasSetTextAction() and hasText(host))
        compose.onNode(hasText(ConnectText.CONNECT) and hasClickAction()).performScrollTo().whenStill(compose).performClick()

        // The plain-http step is its Continue button: the notice text alone also shows under the
        // field as soon as http:// is selected, before Connect has answered.
        val warning = hasText(ConnectText.CONTINUE) and hasClickAction()
        val form = hasText(SignInText.USERNAME)
        // Whichever screen comes after Connect: the plain-http notice, the sign-in form (an https
        // server goes on by itself), or the target (already signed in).
        waitFor(compose, "the plain-http Continue step, the sign-in form or $FIRST_COMMUNITY", warning or form or target)
        if (DeviceUi.exists(compose, target) &&
            !DeviceUi.exists(compose, form)
        ) {
            return
        }
        if (DeviceUi.exists(compose, warning) &&
            !DeviceUi.exists(compose, form)
        ) {
            compose.onNode(hasText(ConnectText.CONTINUE) and hasClickAction()).whenStill(compose).performClick()
            waitFor(compose, "the sign-in form after Continue", form)
        }

        val fields = compose.onAllNodes(hasSetTextAction())
        fields[0].performTextInput(user)
        fields[1].performTextInput(password)
        compose.onNode(hasText(SignInText.SIGN_IN) and hasClickAction()).whenStill(compose).performClick()

        waitFor(compose, "the target screen after signing in", target)
    }

    /** Connect to [server] and stop on the sign-in form, past the plain-http step if there is one. */
    fun toForm(compose: ComposeTestRule, server: String) {
        DeviceUi.waitUntilAtLeastOneExists(compose, hasSetTextAction(), timeoutMs)
        compose.onNode(hasSetTextAction()).performTextInput(server)
        val host = server.removePrefix("http://").removePrefix("https://").trimEnd('/')
        waitFor(compose, "the typed server address in the field", hasSetTextAction() and hasText(host))
        compose.onNode(hasText(ConnectText.CONNECT) and hasClickAction()).performScrollTo().whenStill(compose).performClick()
        val warning = hasText(ConnectText.CONTINUE) and hasClickAction()
        val form = hasText(SignInText.USERNAME)
        waitFor(compose, "the plain-http Continue step or the sign-in form", warning or form)
        if (DeviceUi.exists(compose, warning) && !DeviceUi.exists(compose, form)) {
            compose.onNode(warning).whenStill(compose).performClick()
            waitFor(compose, "the sign-in form after Continue", form)
        }
    }

    /**
     * Waits for [matcher], and when it never shows says what was on screen instead: a bare
     * timeout names the condition only, which cannot tell a slow screen from a wrong one.
     */
    private fun waitFor(compose: ComposeTestRule, what: String, matcher: SemanticsMatcher) {
        try {
            DeviceUi.waitUntilAtLeastOneExists(compose, matcher, timeoutMs)
        } catch (timeout: AssertionError) {
            throw DeviceUi.timedOut(compose, "Sign-in: waited ${timeoutMs / 1000}s for $what", timeout)
        }
    }
}
