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
import uniffi.semaphore.desktopSignInWarning

class AccountNoticeStoreJvmTest {
    private val notices = MutableSharedFlow<CoreNotice>(extraBufferCapacity = 16)
    private val signedOut: SessionState = SessionState.SignedOut
    private val signedIn: SessionState = SessionState.SignedIn(UserView("u-me", "me", null, null))
    private val session = MutableStateFlow(signedOut)
    private var account = "https://a.test|u-me"
    private var storeFailed = false

    // Unconfined: each emission is handled before the line after it.
    private fun store() = AccountNoticeStore(notices, session, CoroutineScope(Dispatchers.Unconfined), { account }, { storeFailed })

    @Test
    fun aDesktopSignInIsKeptForItsAccountUntilClosed() {
        val store = store()
        notices.tryEmit(CoreNotice.DesktopSignedIn("203.0.113.7", 1))
        assertEquals("203.0.113.7", store.desktopSignIns.value["https://a.test|u-me"]?.ipAddress)
        assertNull(store.desktopSignIns.value["https://b.test|u-me"])
        account = "https://b.test|u-me"
        notices.tryEmit(CoreNotice.DesktopSignedIn(null, 2))
        store.dismissSignIn("https://a.test|u-me")
        assertEquals(setOf("https://b.test|u-me"), store.desktopSignIns.value.keys)
        assertNull(store.desktopSignIns.value.getValue("https://b.test|u-me").ipAddress)
    }

    @Test
    fun theWarningNamesTheAddressOnlyWhenKnown() {
        assertTrue(desktopSignInWarning("203.0.113.7").contains("from 203.0.113.7."))
        assertFalse(desktopSignInWarning(null).contains(" from "))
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
