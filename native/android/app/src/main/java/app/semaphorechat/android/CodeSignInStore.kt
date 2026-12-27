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

    /** The server core is on: while a code signs in, the code's. */
    fun serverUrl(): String?

    /** Core's words for a text that holds no sign-in code. */
    fun notACode(): String

    /** Whether [url] was a sign-in link; throws with why it started nothing. */
    fun openLink(url: String): Boolean
    fun type(letters: String)

    /** The text of a scanned QR code; throws with a hint to show while scanning goes on. */
    fun scan(text: String)
    fun proceed()
    fun cancel()

    /** The waiting screen is visible, or isn't: core asks the server only while it is. */
    fun shown(shown: Boolean)
}

class CoreCodeSignIn(private val core: SemaphoreCoreInterface) : CodeSignInBackend {
    override fun view(): CodeSignInView = core.codeSignIn()
    override fun words(): CodeSignInWords = uniffi.semaphore.codeSignInWords()
    override fun format(letters: String): String = uniffi.semaphore.formatTypedCode(letters)
    override fun serverUrl(): String? = core.serverInfo()?.url
    override fun notACode(): String = uniffi.semaphore.notASignInCode()
    override fun openLink(url: String): Boolean = core.openSignInLink(url)
    override fun type(letters: String) = core.typeSignInCode(letters)
    override fun scan(text: String) = core.scanSignInCode(text)
    override fun proceed() = core.continueCodeSignIn()
    override fun cancel() = core.cancelCodeSignIn()
    override fun shown(shown: Boolean) = core.setCodeSignInShown(shown)
}

/**
 * Signing in with a code: the screen over the signed-out ones, from the typed letters or an
 * opened link to core's "Signed in as". The steps and their words are core's; this adds the
 * typing and scanning screens and which buttons a failure has. Kept here, not in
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

    /** The scanner is up: under a typing screen or core's steps it is gone. */
    private var scanning: CodeSignInScreenState.Scanning? = null

    /** The attempt was scanned here, so it can be scanned again. */
    private var scanned = false

    /** The attempt was typed here: its server's sign-in is underneath, and it can be typed again. */
    private var typed = false

    /** The server of a code that signed in, kept until the session takes it ([takeServer]). */
    private var signedInServer: String? = null

    /** The session took this attempt's server before the store saw it signed in. */
    private var taken = false

    init {
        scope.launch { views.collect { publish() } }
    }

    /** "Type the code", on a server's sign-in screen. */
    @Synchronized
    fun openTyping() {
        val words = backend.words()
        typing = CodeSignInScreenState.Typing(words.typeTheCode, words.typePrompt, PrivateText(""))
        scanning = null
        publish()
    }

    /** "Scan a code", and "Scan again" after a failed scan. */
    @Synchronized
    fun openScanning() {
        if (backend.view().step != CodeSignInStep.Idle) backend.cancel()
        val words = backend.words()
        typing = null
        scanning = CodeSignInScreenState.Scanning(words.scanACode, words.scanPrompt, words.typeTheCode)
        publish()
    }

    /**
     * A code the scanner read: the hint to show while it goes on scanning, or null once there is
     * nothing more to scan (it started an attempt, or the scanner was left). [text] is a secret.
     */
    @Synchronized
    fun onScanned(text: String): String? {
        if (scanning == null) return null
        forgetServer()
        try {
            backend.scan(text)
        } catch (failure: CoreException) {
            return failureText(failure, "")
        }
        scanning = null
        typed = false
        scanned = true
        publish()
        return null
    }

    @Synchronized
    fun onLettersChange(letters: String) {
        val kept = backend.format(letters)
        // A pasted text with no one code in it leaves the field empty, and says why.
        val error = backend.notACode().takeIf { kept.isEmpty() && letters.length > 1 }
        typing = typing?.copy(letters = PrivateText(kept), error = error)
        publish()
    }

    @Synchronized
    fun submit() {
        val entry = typing ?: return
        forgetServer()
        try {
            backend.type(entry.letters.text)
            typing = null
            typed = true
            scanned = false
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
            forgetServer()
            if (!backend.openLink(url)) return
            typing = null
            scanning = null
            typed = false
            scanned = false
        } catch (failure: CoreException) {
            onRefused(failureText(failure, ""))
        }
        publish()
    }

    /** "Sign in" and "Continue", on the question. */
    @Synchronized
    fun confirm() {
        forgetServer()
        backend.proceed()
        publish()
    }

    /** Cancel and Back. */
    @Synchronized
    fun cancel() {
        typing = null
        scanning = null
        if (backend.view().step != CodeSignInStep.Idle) backend.cancel()
        publish()
    }

    /** The failure's first button: "Type the code" after a typed attempt, "Scan again" after a scan. */
    @Synchronized
    fun retry() {
        backend.cancel()
        if (scanned) openScanning() else openTyping()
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
        scanning = null
        publish()
    }

    fun setShown(shown: Boolean) = backend.shown(shown)

    /**
     * For the session that opens: the code's server, once, or null when no code is signing in. The
     * session and the store's own view of core arrive on different threads, in either order: this
     * answers from core while the attempt is there, else from what the store kept of it.
     */
    @Synchronized
    fun takeServer(): String? {
        signedInServer?.let {
            signedInServer = null
            return it
        }
        val step = backend.view().step
        if (step !is CodeSignInStep.SigningIn && step != CodeSignInStep.SignedIn) return null
        taken = true
        return backend.serverUrl()
    }

    private fun forgetServer() {
        signedInServer = null
        taken = false
    }

    /** The screen for core's view as it is now, which may be newer than the one that was sent. */
    @Synchronized
    private fun publish() {
        val view = backend.view()
        if (view.step != CodeSignInStep.Idle) scanning = null
        shownState.value = when (val step = view.step) {
            CodeSignInStep.Idle -> scanning ?: typing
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
                if (!taken) signedInServer = backend.serverUrl()
                taken = false
                onSignedIn(view.title)
                backend.cancel()
                null
            }
            is CodeSignInStep.Failed -> {
                val words = backend.words()
                CodeSignInScreenState.Failed(
                    view.title,
                    view.body,
                    retry = when {
                        !step.scanAgain -> null
                        typed -> words.typeTheCode
                        scanned -> words.scanAgain
                        else -> null
                    },
                    password = words.useAPassword.takeIf { step.usePassword },
                )
            }
        }
    }
}

private fun CodeSignInStep.underWay(): Boolean =
    this is CodeSignInStep.Connecting || this is CodeSignInStep.Waiting || this is CodeSignInStep.SigningIn
