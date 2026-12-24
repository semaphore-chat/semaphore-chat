// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.SessionState

/**
 * What the app has to say about the account, whatever screen is up: a desktop app signed in, or
 * the device can't keep the session. Made with the session, because core's notices keep no
 * history: a store made later would miss a sign-in.
 */
class AccountNoticeStore(
    notices: Flow<CoreNotice>,
    session: Flow<SessionState>,
    scope: CoroutineScope,
    /** Whose screens these are (`AppModel.account`: server and user). */
    private val account: () -> String,
    /** Core's secret store failed. */
    private val storeFailed: () -> Boolean,
) {
    private val signIns = MutableStateFlow(emptyMap<String, CoreNotice.DesktopSignedIn>())

    /** The latest desktop sign-in not yet closed, by account. */
    val desktopSignIns: StateFlow<Map<String, CoreNotice.DesktopSignedIn>> = signIns

    private val notSaved = MutableStateFlow(false)

    /** Signed in on a device that won't remember it: said once per run. */
    val signInNotSaved: StateFlow<Boolean> = notSaved

    private var warned = false

    init {
        // Undispatched: listening before this returns.
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            notices.collect { notice ->
                if (notice is CoreNotice.DesktopSignedIn) signIns.update { it + (account() to notice) }
            }
        }
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            session.collect { state ->
                if (state !is SessionState.SignedIn) {
                    notSaved.value = false
                } else if (!warned && storeFailed()) {
                    warned = true
                    notSaved.value = true
                }
            }
        }
    }

    /** For the sign-in screen: the saved session could not be read. */
    fun storeUnavailable(): Boolean = storeFailed()

    fun dismissSignIn(account: String) = signIns.update { it - account }

    fun dismissNotSaved() {
        notSaved.value = false
    }
}
