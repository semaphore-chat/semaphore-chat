// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.SessionState
import uniffi.semaphore.UserView
import uniffi.semaphore.newSignInWarning

class AccountNoticeStoreJvmTest {
    private val notices = MutableSharedFlow<CoreNotice>(extraBufferCapacity = 16)
    private val signedOut: SessionState = SessionState.SignedOut
    private val signedIn: SessionState = SessionState.SignedIn(UserView("u-me", "me", null, null))
    private val session = MutableStateFlow(signedOut)
    private var storeFailed = false

    // Unconfined: each emission is handled before the line after it.
    private fun store() = AccountNoticeStore(notices, session, CoroutineScope(Dispatchers.Unconfined), { storeFailed })

    // Filed by the user it was sent to, so a notice that arrives during an account switch can't
    // show for the account before or after it.
    @Test
    fun aSignInElsewhereIsKeptForItsAccountUntilClosed() {
        val store = store()
        session.value = signedIn
        notices.tryEmit(CoreNotice.DesktopSignedIn("u-other", "203.0.113.7", 1, false))
        assertNull(store.newSignIns.value["u-me"])
        assertEquals("203.0.113.7", store.newSignIns.value["u-other"]?.ipAddress)
        notices.tryEmit(CoreNotice.DesktopSignedIn("u-me", null, 2, false))
        store.dismissSignIn("u-other")
        assertEquals(setOf("u-me"), store.newSignIns.value.keys)
        assertNull(store.newSignIns.value.getValue("u-me").ipAddress)
    }

    @Test
    fun aLaterSignInKeepsTheWarningAboutAConnectedProvider() {
        val store = store()
        notices.tryEmit(CoreNotice.DesktopSignedIn("u-me", null, 1, true))
        notices.tryEmit(CoreNotice.DesktopSignedIn("u-me", "203.0.113.7", 2, false))
        assertTrue(store.newSignIns.value.getValue("u-me").providerLinked)
        store.dismissSignIn("u-me")
        notices.tryEmit(CoreNotice.DesktopSignedIn("u-me", null, 3, false))
        assertFalse(store.newSignIns.value.getValue("u-me").providerLinked)
    }

    @Test
    fun theWarningNamesTheAddressOnlyWhenKnown() {
        assertTrue(newSignInWarning("203.0.113.7", false).contains("from 203.0.113.7."))
        assertFalse(newSignInWarning(null, false).contains(" from "))
        assertTrue(newSignInWarning(null, true).contains("disconnect it in Settings > Sessions on the web."))
    }

    @Test
    fun aSessionThatCannotBeKeptIsSaidOncePerRun() {
        storeFailed = true
        val store = store()
        assertFalse(store.signInNotSaved.value)
        session.value = signedIn
        assertTrue(store.signInNotSaved.value)
        store.dismissNotSaved()
        session.value = signedOut
        session.value = signedIn
        assertFalse(store.signInNotSaved.value)
    }

    @Test
    fun aWorkingStoreSaysNothing() {
        val store = store()
        session.value = signedIn
        assertFalse(store.signInNotSaved.value)
        assertFalse(store.storeUnavailable())
    }
}
