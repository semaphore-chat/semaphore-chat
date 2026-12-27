// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CodeSignInScreenState
import app.semaphorechat.android.screens.ConnectText
import app.semaphorechat.android.screens.SignInText
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CodeSignInFailure
import uniffi.semaphore.CodeSignInStep
import uniffi.semaphore.CodeSignInView
import uniffi.semaphore.CodeSignInWords
import uniffi.semaphore.CoreException

/** The screens' half of signing in with a code, over a faked core. */
class CodeSignInStoreTest {
    private class Fake : CodeSignInBackend {
        val views = MutableStateFlow(CodeSignInView("", "", null, CodeSignInStep.Idle))
        val calls = mutableListOf<String>()
        var refusal: String? = null

        fun set(step: CodeSignInStep, title: String = "T", body: String = "B", alert: String? = null) {
            views.value = CodeSignInView(title, body, alert, step)
        }

        override fun view() = views.value
        override fun words() = CodeSignInWords(
            scanACode = "Scan",
            scanACodeHint = "Hint",
            typeTheCode = "Type the code",
            scanPrompt = "Prompt",
            cameraNeeded = "Needs camera",
            cameraInCall = "In a call",
            cameraFailed = "Camera failed",
            typeNeedsServer = "Server first",
            typePrompt = "Enter",
            scanAgain = "Again",
            useAPassword = "Use a password",
        )

        override fun scan(text: String) {
            calls += "scan $text"
            refusal?.let { throw CoreException.Failed(it) }
            set(CodeSignInStep.Connecting("chat.example.com"))
        }
        override fun format(letters: String) = if (letters.length > 9) "" else letters.uppercase()
        override fun notACode() = "That isn't a code."
        override fun serverUrl(): String? = "https://chat.example.com"

        override fun openLink(url: String): Boolean {
            calls += "link"
            refusal?.let { throw CoreException.Failed(it) }
            if (url == "not ours") return false
            set(CodeSignInStep.Confirm("chat.example.com", insecure = false, fromOutside = true))
            return true
        }

        override fun type(letters: String) {
            calls += "type $letters"
            refusal?.let { throw CoreException.Failed(it) }
            set(CodeSignInStep.Connecting("chat.example.com"))
        }

        override fun proceed() {
            calls += "proceed"
        }

        override fun cancel() {
            calls += "cancel"
            set(CodeSignInStep.Idle, "", "")
        }

        override fun shown(shown: Boolean) {
            calls += "shown $shown"
        }
    }

    private val core = Fake()
    private val passwords = mutableListOf<String>()
    private val welcomes = mutableListOf<String>()
    private val refusals = mutableListOf<String>()
    private val store = CodeSignInStore(
        core,
        CoroutineScope(Dispatchers.Unconfined),
        core.views,
        onPassword = { passwords += it },
        onSignedIn = { welcomes += it },
        onRefused = { refusals += it },
    )

    private val state get() = store.state.value

    private fun failed(failure: CodeSignInFailure, again: Boolean, password: Boolean) =
        CodeSignInStep.Failed(failure, "chat.example.com", again, password)

    private fun type() {
        store.openTyping()
        store.onLettersChange("kxrtwmpb")
        store.submit()
    }

    @Test
    fun typingFormatsAsCoreDoesAndShowsWhyNothingStarted() {
        store.openTyping()
        store.onLettersChange("abc")
        assertEquals("ABC", (state as CodeSignInScreenState.Typing).letters.text)
        core.refusal = "That isn't a Semaphore Chat code."
        store.submit()
        assertEquals("That isn't a Semaphore Chat code.", (state as CodeSignInScreenState.Typing).error)
        store.onLettersChange("abcd")
        assertNull((state as CodeSignInScreenState.Typing).error)
    }

    @Test
    fun cancelFromTypingAsksCoreNothing() {
        store.openTyping()
        store.cancel()
        assertNull(state)
        assertEquals(emptyList<String>(), core.calls)
    }

    @Test
    fun eachStepHasItsScreen() {
        type()
        assertEquals(CodeSignInScreenState.Progress("T"), state)
        core.set(CodeSignInStep.Waiting("chat.example.com", PrivateText("482 913")), alert = "Trying")
        assertEquals(
            CodeSignInScreenState.Waiting("T", "B", PrivateText("482 913"), "chat.example.com", "Trying"),
            state,
        )
        core.set(CodeSignInStep.SigningIn("chat.example.com"))
        assertEquals(CodeSignInScreenState.Progress("T"), state)
        core.set(CodeSignInStep.Confirm("x", insecure = true, fromOutside = false))
        assertEquals(CodeSignInScreenState.Question("T", "B", true, ConnectText.CONTINUE), state)
        core.set(CodeSignInStep.Confirm("x", insecure = false, fromOutside = true))
        assertEquals(CodeSignInScreenState.Question("T", "B", false, SignInText.SIGN_IN), state)
        store.confirm()
        assertEquals("proceed", core.calls.last())
        store.cancel()
        assertNull(state)
        assertEquals("cancel", core.calls.last())
    }

    @Test
    fun signedInIsSaidOnceAndCleared() {
        type()
        core.set(CodeSignInStep.SignedIn, "Signed in as Ana")
        assertEquals(listOf("Signed in as Ana"), welcomes)
        assertEquals("cancel", core.calls.last())
        assertNull(state)
    }

    /** The store's own collector may run before the session's: the server is kept, and given once. */
    @Test
    fun theCodesServerIsKeptAfterTheStoreHasClearedTheAttempt() {
        assertNull(store.takeServer())
        type()
        core.set(CodeSignInStep.SigningIn("chat.example.com"))
        core.set(CodeSignInStep.SignedIn, "Signed in as Ana")
        assertEquals("cancel", core.calls.last())
        assertEquals("https://chat.example.com", store.takeServer())
        assertNull("only once", store.takeServer())
    }

    /** The other order: the session's collector first, then the store's. */
    @Test
    fun theCodesServerGivenWhileSigningInIsNotKeptForTheNextSession() {
        type()
        core.set(CodeSignInStep.SigningIn("chat.example.com"))
        assertEquals("https://chat.example.com", store.takeServer())
        core.set(CodeSignInStep.SignedIn, "Signed in as Ana")
        assertNull(store.takeServer())
    }

    @Test
    fun pastedTextWithoutOneCodeSaysItIsNotOne() {
        store.openTyping()
        store.onLettersChange("chat.example.com")
        assertEquals("", (state as CodeSignInScreenState.Typing).letters.text)
        assertEquals("That isn't a code.", (state as CodeSignInScreenState.Typing).error)
    }

    @Test
    fun aTypedFailureCanBeTypedAgain() {
        type()
        core.set(failed(CodeSignInFailure.EXPIRED, again = true, password = false))
        assertEquals(CodeSignInScreenState.Failed("T", "B", retry = "Type the code"), state)
        store.retry()
        assertEquals("", (state as CodeSignInScreenState.Typing).letters.text)
    }

    @Test
    fun aLinkFromOutsideHasNothingToTypeAgain() {
        store.openLink("link")
        core.set(failed(CodeSignInFailure.EXPIRED, again = true, password = false))
        assertEquals(CodeSignInScreenState.Failed("T", "B"), state)
        core.set(failed(CodeSignInFailure.REFUSED, again = true, password = true))
        assertEquals(CodeSignInScreenState.Failed("T", "B", password = "Use a password"), state)
    }

    @Test
    fun aPasswordAfterATypedCodeStaysOnThatSignIn() {
        type()
        core.set(failed(CodeSignInFailure.OFF, again = false, password = true))
        store.usePassword()
        assertNull(state)
        assertEquals(emptyList<String>(), passwords)
    }

    @Test
    fun aPasswordAfterALinkGoesToItsServer() {
        store.openLink("link")
        core.set(failed(CodeSignInFailure.OFF, again = false, password = true))
        store.usePassword()
        assertEquals(listOf("chat.example.com"), passwords)
        assertNull(state)
    }

    @Test
    fun aSecondLinkLeavesAnAttemptUnderWayAlone() {
        type()
        core.set(CodeSignInStep.Waiting("chat.example.com", PrivateText("482 913")))
        core.calls.clear()
        store.openLink("link")
        assertEquals(emptyList<String>(), core.calls)
        core.set(failed(CodeSignInFailure.EXPIRED, again = true, password = false))
        assertEquals("still the typed attempt", "Type the code", (state as CodeSignInScreenState.Failed).retry)
    }

    @Test
    fun aLinkThatIsNotOursOrIsRefused() {
        store.openTyping()
        store.openLink("not ours")
        assertEquals("", (state as CodeSignInScreenState.Typing).letters.text)
        core.refusal = "You're already signed in"
        store.openLink("link")
        assertEquals(listOf("You're already signed in"), refusals)
    }

    @Test
    fun aScanIsSentOnceAndCoresScreenTakesOver() {
        store.openScanning()
        assertEquals(CodeSignInScreenState.Scanning("Scan", "Prompt", "Type the code"), store.state.value)
        assertNull(store.onScanned("a code"))
        // A second frame's read after the hit starts nothing.
        assertNull(store.onScanned("a code"))
        assertEquals(listOf("scan a code"), core.calls)
        assertEquals(CodeSignInScreenState.Progress("T"), store.state.value)
    }

    @Test
    fun aCodeThatIsNotOursIsAHintAndScanningGoesOn() {
        store.openScanning()
        core.refusal = "Not a code."
        assertEquals("Not a code.", store.onScanned("a menu"))
        assertEquals("Scan", (store.state.value as CodeSignInScreenState.Scanning).title)
    }

    @Test
    fun aReadThatArrivesAfterBackStartsNothing() {
        store.openScanning()
        store.cancel()
        assertNull(store.onScanned("a code"))
        assertNull(store.state.value)
        assertEquals(emptyList<String>(), core.calls)
    }

    @Test
    fun aFailedScanCanBeScannedAgain() {
        store.openScanning()
        store.onScanned("a code")
        core.set(CodeSignInStep.Failed(CodeSignInFailure.EXPIRED, "chat.example.com", scanAgain = true, usePassword = false))
        assertEquals("Again", (store.state.value as CodeSignInScreenState.Failed).retry)
        store.retry()
        assertEquals("Scan", (store.state.value as CodeSignInScreenState.Scanning).title)
    }

    @Test
    fun usingAPasswordAfterAScanGoesToThatServer() {
        store.openScanning()
        store.onScanned("a code")
        core.set(CodeSignInStep.Failed(CodeSignInFailure.OFF, "chat.example.com", scanAgain = false, usePassword = true))
        store.usePassword()
        assertEquals(listOf("chat.example.com"), passwords)
    }

    @Test
    fun typingFromTheScannerAndALinkBothReplaceIt() {
        store.openScanning()
        store.openTyping()
        assertEquals("Type the code", (store.state.value as CodeSignInScreenState.Typing).title)
        store.openScanning()
        store.openLink("a link")
        assertTrue(store.state.value is CodeSignInScreenState.Question)
        store.cancel()
        assertNull(store.state.value)
    }
}
