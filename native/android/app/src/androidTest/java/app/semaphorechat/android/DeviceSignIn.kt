// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.test.ComposeTimeoutException
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.printToString
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.screens.ConnectText
import app.semaphorechat.android.screens.INSECURE_WARNING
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
        compose.waitUntilAtLeastOneExists(hasSetTextAction(), timeoutMs)
        compose.onNode(hasSetTextAction()).performTextInput(server)
        // The field shows what was typed before Connect is pressed: Connect is disabled while it
        // is blank, and a press on a disabled button does nothing (and says nothing).
        waitFor(compose, "the typed server address in the field", hasSetTextAction() and hasText(server))
        compose.onNode(hasText(ConnectText.CONNECT) and hasClickAction()).performClick()

        val warning = hasText(INSECURE_WARNING)
        val form = hasText(SignInText.USERNAME)
        // Whichever screen comes after Connect: the plain-http notice, the sign-in form (an https
        // server goes on by itself), or the target (already signed in).
        waitFor(compose, "the HTTPS notice, the sign-in form or $FIRST_COMMUNITY", warning or form or target)
        if (compose.onAllNodes(target).fetchSemanticsNodes().isNotEmpty() &&
            compose.onAllNodes(form).fetchSemanticsNodes().isEmpty()
        ) {
            return
        }
        if (compose.onAllNodes(warning).fetchSemanticsNodes().isNotEmpty() &&
            compose.onAllNodes(form).fetchSemanticsNodes().isEmpty()
        ) {
            compose.onNode(hasText(ConnectText.CONTINUE) and hasClickAction()).performClick()
            waitFor(compose, "the sign-in form after Continue", form)
        }

        val fields = compose.onAllNodes(hasSetTextAction())
        fields[0].performTextInput(user)
        fields[1].performTextInput(password)
        compose.onNode(hasText(SignInText.SIGN_IN) and hasClickAction()).performClick()

        waitFor(compose, "the target screen after signing in", target)
    }

    /**
     * Waits for [matcher], and when it never shows says what was on screen instead: a bare
     * timeout names the condition only, which cannot tell a slow screen from a wrong one.
     */
    private fun waitFor(compose: ComposeTestRule, what: String, matcher: SemanticsMatcher) {
        try {
            compose.waitUntilAtLeastOneExists(matcher, timeoutMs)
        } catch (timeout: ComposeTimeoutException) {
            val tree = runCatching { compose.onRoot().printToString(maxDepth = Int.MAX_VALUE) }
                .getOrElse { "(no semantics tree: ${it.message})" }
            throw AssertionError("Sign-in: waited ${timeoutMs / 1000}s for $what. On screen:\n$tree", timeout)
        }
    }
}
