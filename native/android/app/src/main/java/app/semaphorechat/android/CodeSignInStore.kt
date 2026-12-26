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
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.semaphore.CodeSignInStep
import uniffi.semaphore.CodeSignInView
import uniffi.semaphore.CodeSignInWords
import uniffi.semaphore.CoreException
import uniffi.semaphore.SemaphoreCoreInterface

/**
 * What signing in with a code asks of core (the new device's half). Links and letters are
 * secrets: nothing here logs or keeps them.
 */
interface CodeSignInBackend {
    /** Core's attempt as it is now. */
    fun view(): CodeSignInView
    fun words(): CodeSignInWords
    fun format(letters: String): String

    /** Whether [url] was a sign-in link; throws with why it started nothing. */
    fun openLink(url: String): Boolean
    fun type(letters: String)
    fun proceed()
    fun cancel()

    /** The waiting screen is visible, or isn't: core asks the server only while it is. */
    fun shown(shown: Boolean)
}

class CoreCodeSignIn(private val core: SemaphoreCoreInterface) : CodeSignInBackend {
    override fun view(): CodeSignInView = core.codeSignIn()
    override fun words(): CodeSignInWords = uniffi.semaphore.codeSignInWords()
    override fun format(letters: String): String = uniffi.semaphore.formatTypedCode(letters)
    override fun openLink(url: String): Boolean = core.openSignInLink(url)
    override fun type(letters: String) = core.typeSignInCode(letters)
    override fun proceed() = core.continueCodeSignIn()
    override fun cancel() = core.cancelCodeSignIn()
    override fun shown(shown: Boolean) = core.setCodeSignInShown(shown)
}

/**
 * Signing in with a code: the screen over the signed-out ones, from the typed letters or an
 * opened link to core's "Signed in as". The steps and their words are core's; this adds the
 * typing screen and which buttons a failure has on a phone that can't scan yet. Kept here, not in
 * saved instance state: the letters and digits are never written anywhere.
 */
class CodeSignInStore(
    private val backend: CodeSignInBackend,
    scope: CoroutineScope,
    views: StateFlow<CodeSignInView>,
    /** "Use a password" after a link from outside: that server's sign-in. */
    private val onPassword: (server: String) -> Unit,
    /** "Signed in as Ana", once. */
    private val onSignedIn: (String) -> Unit,
    /** Why a link or a code started nothing while there is no screen to say it on. */
    private val onRefused: (String) -> Unit,
) {
    private val shownState = MutableStateFlow<CodeSignInScreenState?>(null)

    /** The screen to show, or null. */
    val state: StateFlow<CodeSignInScreenState?> = shownState

    private var typing: CodeSignInScreenState.Typing? = null

    /** The attempt was typed here: its server's sign-in is underneath, and it can be typed again. */
    private var typed = false

    init {
        scope.launch { views.collect { publish() } }
    }

    /** "Type the code", on a server's sign-in screen. */
    @Synchronized
    fun openTyping() {
        val words = backend.words()
        typing = CodeSignInScreenState.Typing(words.typeTheCode, words.typePrompt, PrivateText(""))
        publish()
    }

    @Synchronized
    fun onLettersChange(letters: String) {
        typing = typing?.copy(letters = PrivateText(backend.format(letters)), error = null)
        publish()
    }

    @Synchronized
    fun submit() {
        val entry = typing ?: return
        try {
            backend.type(entry.letters.text)
            typing = null
            typed = true
        } catch (failure: CoreException) {
            typing = entry.copy(error = failureText(failure, ""))
        }
        publish()
    }

    /** A sign-in link another app opened this one with. */
    @Synchronized
    fun openLink(url: String) {
        // Core leaves an attempt under way alone, and so does this.
        if (backend.view().step.underWay()) return
        try {
            if (!backend.openLink(url)) return
            typing = null
            typed = false
        } catch (failure: CoreException) {
            onRefused(failureText(failure, ""))
        }
        publish()
    }

    /** "Sign in" and "Continue", on the question. */
    fun confirm() {
        backend.proceed()
        publish()
    }

    /** Cancel and Back. */
    @Synchronized
    fun cancel() {
        typing = null
        if (backend.view().step != CodeSignInStep.Idle) backend.cancel()
        publish()
    }

    /** "Type the code" after a failed typed attempt. */
    @Synchronized
    fun retry() {
        backend.cancel()
        openTyping()
    }

    /** "Use a password". */
    @Synchronized
    fun usePassword() {
        val server = (backend.view().step as? CodeSignInStep.Failed)?.server
        val elsewhere = !typed
        cancel()
        if (elsewhere && server != null) onPassword(server)
    }

    /** Signed in some other way: there is nothing to type any more. */
    @Synchronized
    fun clear() {
        typing = null
        publish()
    }

    fun setShown(shown: Boolean) = backend.shown(shown)

    /** Whether core is signing in: the session that opens is on the code's server. */
    fun signingIn(): Boolean = backend.view().step.let { it is CodeSignInStep.SigningIn || it == CodeSignInStep.SignedIn }

    /** The screen for core's view as it is now, which may be newer than the one that was sent. */
    @Synchronized
    private fun publish() {
        val view = backend.view()
        shownState.value = when (val step = view.step) {
            CodeSignInStep.Idle -> typing
            is CodeSignInStep.Confirm -> CodeSignInScreenState.Question(
                view.title,
                view.body,
                insecure = step.insecure,
                confirm = if (step.fromOutside) SignInText.SIGN_IN else ConnectText.CONTINUE,
            )
            is CodeSignInStep.Connecting, is CodeSignInStep.SigningIn ->
                CodeSignInScreenState.Progress(view.title, view.alert)
            is CodeSignInStep.Waiting ->
                CodeSignInScreenState.Waiting(view.title, view.body, step.digits, step.server, view.alert)
            CodeSignInStep.SignedIn -> {
                typing = null
                onSignedIn(view.title)
                backend.cancel()
                null
            }
            is CodeSignInStep.Failed -> {
                val words = backend.words()
                CodeSignInScreenState.Failed(
                    view.title,
                    view.body,
                    retry = words.typeTheCode.takeIf { step.scanAgain && typed },
                    password = words.useAPassword.takeIf { step.usePassword },
                )
            }
        }
    }
}

private fun CodeSignInStep.underWay(): Boolean =
    this is CodeSignInStep.Connecting || this is CodeSignInStep.Waiting || this is CodeSignInStep.SigningIn
