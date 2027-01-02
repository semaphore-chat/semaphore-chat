// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import uniffi.semaphore.SignInWords
import uniffi.semaphore.SignInMethodsView
import app.semaphorechat.android.screens.SignInMethodsModel
import app.semaphorechat.android.screens.AppearanceLoad
import app.semaphorechat.android.screens.CustomChange
import app.semaphorechat.android.screens.ChannelLevel
import app.semaphorechat.android.screens.IntensityChoice
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.ModeChoice
import app.semaphorechat.android.screens.NotificationValues
import app.semaphorechat.android.screens.NotificationsForm
import app.semaphorechat.android.screens.Picture
import app.semaphorechat.android.screens.PictureKind
import app.semaphorechat.android.screens.ProfileField
import app.semaphorechat.android.screens.ProfileForm
import app.semaphorechat.android.screens.SessionConfirm
import app.semaphorechat.android.screens.SettingsText
import app.semaphorechat.android.screens.SignOutPhase
import androidx.compose.ui.graphics.ImageBitmap
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.AccentColor
import uniffi.semaphore.Appearance
import uniffi.semaphore.AppearancePatch
import uniffi.semaphore.AppearanceView
import uniffi.semaphore.CoreException
import uniffi.semaphore.E2eeAnswer
import uniffi.semaphore.ErrorView
import uniffi.semaphore.ImageChange
import uniffi.semaphore.LoadState
import uniffi.semaphore.NotificationSettings
import uniffi.semaphore.NotificationSettingsPatch
import uniffi.semaphore.NotificationSettingsView
import uniffi.semaphore.NotifyLevel
import uniffi.semaphore.NotifySound
import uniffi.semaphore.Profile
import uniffi.semaphore.ProfileEditView
import uniffi.semaphore.ProfilePatch
import uniffi.semaphore.ProfileView
import uniffi.semaphore.Rgb
import uniffi.semaphore.SessionRow
import uniffi.semaphore.SessionsView
import uniffi.semaphore.ThemeIntensity
import uniffi.semaphore.ThemeMode
import uniffi.semaphore.ThemeSettings
import uniffi.semaphore.UserView

/** The settings' stores over a fake backend: no core, no clock but the test's. */
@OptIn(ExperimentalCoroutinesApi::class)
class SettingsStoreTest {
    internal class FakeBackend : SettingsBackend {
        var notify = NotificationSettingsView(LoadState.Ready, aSettings())
        var sessionsView = SessionsView(LoadState.Ready, emptyList(), false)
        var appearanceView = AppearanceView(LoadState.Ready, anAppearance())
        var profileView = ProfileView(LoadState.Ready, aProfile())
        var edit = ProfileEditView(false, null, null)

        val notifyPatches = mutableListOf<NotificationSettingsPatch>()
        val revoked = mutableListOf<String>()
        var revokedOthers = 0
        var othersCount = 2u
        val appearancePatches = mutableListOf<AppearancePatch>()
        val profilePatches = mutableListOf<ProfilePatch>()
        var signedOut = 0

        var fails = false
        var gate: CompletableDeferred<Unit>? = null

        private suspend fun call() {
            gate?.await()
            if (fails) throw CoreException.Server("FORBIDDEN", 403u, "no", false, null)
        }

        override fun notificationSettings() = notify
        override suspend fun updateNotificationSettings(patch: NotificationSettingsPatch) {
            call()
            notifyPatches += patch
        }

        override fun sessions() = sessionsView
        var methods: SignInMethodsModel? = null
        override fun signInMethods() = methods
        override suspend fun revokeSession(id: String) {
            call()
            revoked += id
        }

        override suspend fun revokeOtherSessions(): UInt {
            call()
            revokedOthers++
            return othersCount
        }

        override fun appearance() = appearanceView
        var appearanceRetries = 0
        var appearanceReads = 0
        override suspend fun retryAppearanceSave() {
            appearanceRetries++
        }
        override fun retryAppearanceRead() {
            appearanceReads++
        }
        override suspend fun updateAppearance(patch: AppearancePatch) {
            call()
            appearancePatches += patch
        }

        override fun profile(userId: String) = profileView
        override fun profileEdit() = edit
        override suspend fun updateProfile(patch: ProfilePatch) {
            call()
            profilePatches += patch
        }

        override suspend fun signOut() {
            call()
            signedOut++
        }
    }

    @Test
    fun theFriendRequestSwitchFollowsTheServerHavingTheSetting() {
        val without = notificationValues(aSettings())
        assertNull("a server without it has no switch", without.friendRequests)
        assertNull(notificationPatch(without, without, null, "UTC").friendRequests)

        val saved = notificationValues(aSettings().copy(friendRequests = true))
        assertEquals(true, saved.friendRequests)
        val off = saved.copy(friendRequests = false)
        assertEquals(1, off.changesFrom(saved))
        assertEquals(false, notificationPatch(off, saved, null, "UTC").friendRequests)
    }

    private companion object {
        fun aSettings(
            enabled: Boolean = true,
            level: NotifyLevel = NotifyLevel.MENTIONS,
            dnd: Boolean = false,
            start: String? = null,
            end: String? = null,
            zone: String? = null,
            playSound: Boolean = true,
        ) = NotificationSettings(
            desktopEnabled = enabled,
            playSound = playSound,
            sound = NotifySound.DEFAULT,
            dnd = dnd,
            dndStart = start,
            dndEnd = end,
            dndTimezone = zone,
            defaultLevel = level,
            dmNotifications = true,
        )

        fun anAppearance(base: Rgb = Rgb(0x8Eu, 0x75u, 0xFFu), match: Boolean = false, mode: ThemeMode = ThemeMode.DARK) = Appearance(
            mode = mode,
            accent = AccentColor.PURPLE,
            intensity = ThemeIntensity.MINIMAL,
            base = base,
            matchSystem = match,
            loadRemoteContent = true,
        )

        fun aProfile(name: String? = "Alex Rivera", status: String? = null, bio: String? = null, avatar: String? = null, banner: String? = null) = Profile(
            user = UserView("u-me", "alex", name, avatar),
            bio = bio,
            status = status,
            bannerFileId = banner,
            isMe = true,
        )

        fun row(id: String, name: String?, current: Boolean = false, ip: String? = null) =
            SessionRow(id, name, ip, 0L, 1_000_000L, 9_000_000L, current, false)

        fun failed() = LoadState.Failed(ErrorView("CLIENT_UNREACHABLE", "x", true, null))

        fun picked(name: String = "me.png", mime: String = "image/png", size: Long? = 100, bytes: ByteArray = byteArrayOf(1, 2, 3)) =
            PickedFile(name, size, mime) { bytes }
    }

    /** The bytes of a picture are read on the IO dispatcher, a real thread: wait for it. */
    private fun TestScope.settle(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 10_000_000_000L
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            runCurrent()
            Thread.sleep(5)
        }
    }

    // ----- notifications --------------------------------------------------------------------------

    private fun TestScope.notifications(backend: FakeBackend = FakeBackend(), zone: String = "Europe/Berlin") =
        NotificationsStore(backend, this, { zone }).also { it.open() }

    private fun NotificationsStore.ready(): NotificationsForm = (form.value as Load.Ready).value

    @Test
    fun notificationsAreLoadingUntilCoreHasThemThenShowTheServersValues() = runTest {
        val backend = FakeBackend().apply { notify = NotificationSettingsView(LoadState.Loading, aSettings()) }
        val store = notifications(backend)
        store.read()
        assertEquals(Load.Loading, store.form.value)
        backend.notify = NotificationSettingsView(LoadState.Ready, aSettings(level = NotifyLevel.ALL, dnd = true, start = "21:30", end = "06:45"))
        store.read()
        assertEquals(
            NotificationValues(channelLevel = ChannelLevel.All, doNotDisturb = true, dndStart = "21:30", dndEnd = "06:45"),
            store.ready().values,
        )
        assertFalse(store.ready().dirty)
    }

    @Test
    fun aFailedLoadSaysSoAndAnEmptyTimeStaysEmpty() = runTest {
        val backend = FakeBackend().apply { notify = NotificationSettingsView(failed(), aSettings()) }
        val store = notifications(backend)
        store.read()
        assertTrue(store.form.value is Load.Failed)
        backend.notify = NotificationSettingsView(LoadState.Ready, aSettings(start = "", end = ""))
        store.read()
        assertEquals("", store.ready().values.dndStart)
        assertEquals("", store.ready().values.dndEnd)
    }

    @Test
    fun nothingIsReadUntilTheSectionIsShown() = runTest {
        val store = NotificationsStore(FakeBackend(), this, timezone = { "UTC" })
        store.read()
        assertEquals(Load.Loading, store.form.value)
    }

    @Test
    fun editingMakesADraftWithAChangeCountAndResetDropsIt() = runTest {
        val store = notifications().also { it.read() }
        store.change(store.ready().values.copy(playSound = false, channelLevel = ChannelLevel.Nothing))
        assertTrue(store.ready().dirty)
        assertEquals(2, store.ready().changes)
        store.discard()
        assertFalse(store.ready().dirty)
        assertEquals(NotificationValues(), store.ready().values)
    }

    @Test
    fun aNewReadFollowsACleanDraftAndKeepsADirtyOne() = runTest {
        val backend = FakeBackend()
        val store = notifications(backend).also { it.read() }
        backend.notify = NotificationSettingsView(LoadState.Ready, aSettings(level = NotifyLevel.ALL))
        store.read()
        assertEquals(ChannelLevel.All, store.ready().values.channelLevel)
        store.change(store.ready().values.copy(playSound = false))
        backend.notify = NotificationSettingsView(LoadState.Ready, aSettings(level = NotifyLevel.MUTED))
        store.read()
        assertFalse("the edit survives", store.ready().values.playSound)
        assertEquals("the saved values follow the server", 2, store.ready().changes)
    }

    @Test
    fun saveSendsTheWholeFormWithTheDevicesTimeZone() = runTest {
        val backend = FakeBackend()
        val store = notifications(backend, "America/Denver").also { it.read() }
        store.change(store.ready().values.copy(channelLevel = ChannelLevel.All, doNotDisturb = true))
        store.change(store.ready().values.copy(dndStart = "23:00"))
        store.save()
        runCurrent()
        val sent = backend.notifyPatches.single()
        assertNull("the account's Desktop notifications are not the phone's to set", sent.desktopEnabled)
        assertEquals(NotifyLevel.ALL, sent.defaultLevel)
        assertNull("the desktop's sound choice stays", sent.sound)
        assertEquals(true, sent.dnd)
        assertEquals("23:00", sent.dndStart)
        assertEquals("08:00", sent.dndEnd)
        assertEquals("America/Denver", sent.dndTimezone)
        assertEquals(true, sent.dmNotifications)
        assertFalse("saved: the bar is gone", store.ready().dirty)
        assertEquals(SettingsText.NOTIFICATIONS_SAVED, store.ready().notice?.text)
        // The next edit takes the notice away.
        store.change(store.ready().values.copy(playSound = false))
        assertNull(store.ready().notice)
    }

    @Test
    fun savingAnotherSettingAbroadLeavesTheHoursInTheirOwnTimeZone() = runTest {
        val backend = FakeBackend().apply {
            notify = NotificationSettingsView(LoadState.Ready, aSettings(dnd = true, start = "22:00", end = "08:00", zone = "Europe/Berlin"))
        }
        val store = notifications(backend, "America/Denver").also { it.read() }
        store.change(store.ready().values.copy(dmNotifications = false))
        store.save()
        runCurrent()
        assertNull(backend.notifyPatches.single().dndTimezone)
        // New hours are this phone's.
        store.change(store.ready().values.copy(dndStart = "23:00"))
        store.save()
        runCurrent()
        assertEquals("America/Denver", backend.notifyPatches.last().dndTimezone)
    }

    @Test
    fun hoursStoredWithoutATimeZoneGetThisDevices() = runTest {
        val backend = FakeBackend().apply {
            notify = NotificationSettingsView(LoadState.Ready, aSettings(dnd = true, start = "22:00", end = "08:00"))
        }
        val store = notifications(backend, "America/Denver").also { it.read() }
        store.change(store.ready().values.copy(dmNotifications = false))
        store.save()
        runCurrent()
        assertEquals("America/Denver", backend.notifyPatches.single().dndTimezone)
    }

    @Test
    fun withoutHoursNoTimeZoneIsSent() = runTest {
        val backend = FakeBackend()
        val store = notifications(backend, "America/Denver").also { it.read() }
        store.change(store.ready().values.copy(dmNotifications = false))
        store.save()
        runCurrent()
        assertNull(backend.notifyPatches.single().dndTimezone)
    }

    @Test
    fun thePatchLeavesTheSoundChoiceAlone() = runTest {
        val backend = FakeBackend()
        val store = notifications(backend).also { it.read() }
        store.change(store.ready().values.copy(playSound = false))
        store.save()
        runCurrent()
        assertNull(backend.notifyPatches.single().sound)
    }

    @Test
    fun savingAnotherSettingLeavesAnAllDayDoNotDisturbWithoutHours() = runTest {
        val backend = FakeBackend().apply { notify = NotificationSettingsView(LoadState.Ready, aSettings(dnd = true)) }
        val store = notifications(backend).also { it.read() }
        store.change(store.ready().values.copy(dmNotifications = false))
        store.save()
        runCurrent()
        val sent = backend.notifyPatches.single()
        assertNull(sent.dndStart)
        assertNull(sent.dndEnd)
        // Off and on again is still all day.
        store.change(store.ready().values.copy(doNotDisturb = false))
        store.change(store.ready().values.copy(doNotDisturb = true))
        assertEquals("", store.ready().values.dndStart)
        assertEquals("", store.ready().values.dndEnd)
        assertFalse(store.ready().dirty)
    }

    @Test
    fun changingOneHourSendsBothAndEmptyingBothClearsThem() = runTest {
        val backend = FakeBackend().apply {
            notify = NotificationSettingsView(LoadState.Ready, aSettings(dnd = true, start = "21:30", end = "06:45"))
        }
        val store = notifications(backend).also { it.read() }
        store.change(store.ready().values.copy(dndEnd = "07:00"))
        store.save()
        runCurrent()
        // Both, as the server may have lost the other one since this was read.
        assertEquals("21:30", backend.notifyPatches.last().dndStart)
        assertEquals("07:00", backend.notifyPatches.last().dndEnd)
        store.change(store.ready().values.copy(dndStart = ""))
        assertFalse("one time alone can't be saved", store.ready().values.valid)
        store.change(store.ready().values.copy(dndEnd = ""))
        store.save()
        runCurrent()
        assertEquals("", backend.notifyPatches.last().dndStart)
        assertEquals("", backend.notifyPatches.last().dndEnd)
    }

    @Test
    fun turningDoNotDisturbOnSendsTheHoursItShows() = runTest {
        val backend = FakeBackend().apply {
            notify = NotificationSettingsView(LoadState.Ready, aSettings(dnd = false, start = "21:30", end = "06:45"))
        }
        val store = notifications(backend).also { it.read() }
        store.change(store.ready().values.copy(doNotDisturb = true))
        store.save()
        runCurrent()
        val sent = backend.notifyPatches.single()
        assertEquals("21:30", sent.dndStart)
        assertEquals("06:45", sent.dndEnd)
    }

    @Test
    fun turningDoNotDisturbOnFreshFillsTheNightAndOffAgainIsNoChange() = runTest {
        val backend = FakeBackend()
        val store = notifications(backend).also { it.read() }
        store.change(store.ready().values.copy(doNotDisturb = true))
        assertEquals("22:00", store.ready().values.dndStart)
        assertEquals("08:00", store.ready().values.dndEnd)
        store.change(store.ready().values.copy(doNotDisturb = false))
        assertFalse(store.ready().dirty)
        store.change(store.ready().values.copy(doNotDisturb = true))
        store.save()
        runCurrent()
        val sent = backend.notifyPatches.single()
        assertEquals("22:00", sent.dndStart)
        assertEquals("08:00", sent.dndEnd)
    }

    @Test
    fun aFailedSaveKeepsTheDraftSaysSoAndTheNextEditStartsOver() = runTest {
        val backend = FakeBackend().apply { fails = true }
        val store = notifications(backend).also { it.read() }
        store.change(store.ready().values.copy(playSound = false))
        store.save()
        runCurrent()
        assertTrue(store.ready().saveFailed)
        assertTrue(store.ready().dirty)
        assertFalse(store.ready().saving)
        store.change(store.ready().values.copy(dmNotifications = false))
        assertFalse(store.ready().saveFailed)
        backend.fails = false
        store.save()
        runCurrent()
        assertFalse(store.ready().dirty)
        assertEquals(false, backend.notifyPatches.single().playSound)
    }

    @Test
    fun aWrongTimeBlocksSaveWhileDoNotDisturbIsOnAndIsLeftOutWhileItIsOff() = runTest {
        val backend = FakeBackend()
        val store = notifications(backend).also { it.read() }
        store.change(store.ready().values.copy(doNotDisturb = true, dndStart = "8am"))
        store.save()
        runCurrent()
        assertTrue("nothing was sent", backend.notifyPatches.isEmpty())
        store.change(store.ready().values.copy(doNotDisturb = false))
        store.save()
        runCurrent()
        val sent = backend.notifyPatches.single()
        assertNull(sent.dndStart)
        assertNull(sent.dndEnd)
        assertEquals(false, sent.dnd)
    }

    @Test
    fun readsDuringASaveDoNotEatTheDraftWhenTheServerRefuses() = runTest {
        val backend = FakeBackend()
        val store = notifications(backend).also { it.read() }
        store.change(store.ready().values.copy(playSound = false))
        backend.gate = CompletableDeferred()
        backend.fails = true
        store.save()
        runCurrent()
        assertTrue(store.ready().saving)
        // Core shows the sent values at once, then takes them back: neither read changes the draft.
        backend.notify = NotificationSettingsView(LoadState.Ready, aSettings(playSound = false))
        store.read()
        backend.notify = NotificationSettingsView(LoadState.Ready, aSettings(playSound = true))
        store.read()
        backend.gate!!.complete(Unit)
        runCurrent()
        assertFalse("the draft is still the user's", store.ready().values.playSound)
        assertTrue(store.ready().saveFailed)
        assertTrue(store.ready().dirty)
    }

    @Test
    fun saveNeedsAChangeAndEditsWaitForASaveInFlight() = runTest {
        val backend = FakeBackend()
        val store = notifications(backend).also { it.read() }
        store.save()
        runCurrent()
        assertTrue(backend.notifyPatches.isEmpty())
        store.change(store.ready().values.copy(playSound = false))
        backend.gate = CompletableDeferred()
        store.save()
        store.save()
        runCurrent()
        store.change(store.ready().values.copy(dmNotifications = false))
        assertTrue("an edit mid-save is ignored", store.ready().values.dmNotifications)
        backend.gate!!.complete(Unit)
        runCurrent()
        assertEquals("one save, not two", 1, backend.notifyPatches.size)
    }

    @Test
    fun flagOnlyMarksADirtyDraftAndLeavingDropsIt() = runTest {
        val store = notifications().also { it.read() }
        store.flag()
        assertFalse(store.ready().flagged)
        store.change(store.ready().values.copy(playSound = false))
        store.flag()
        assertTrue(store.ready().flagged)
        store.change(store.ready().values.copy(playSound = true))
        assertFalse("an edit clears the flag", store.ready().flagged)
        store.change(store.ready().values.copy(playSound = false))
        store.close()
        store.open()
        store.read()
        assertFalse(store.ready().dirty)
    }

    @Test
    fun theReadAfterASaveWaitsForTheCollector() = runTest {
        var reads = 0
        val backend = object : SettingsBackend by FakeBackend() {
            override fun notificationSettings(): NotificationSettingsView {
                reads++
                return NotificationSettingsView(LoadState.Ready, aSettings())
            }
        }
        val queued = mutableListOf<() -> Unit>()
        val store = NotificationsStore(backend, this, { "UTC" }, { queued += it }).also { it.open(); it.read() }
        assertEquals(1, reads)
        store.change((store.form.value as Load.Ready).value.values.copy(playSound = false))
        store.save()
        runCurrent()
        assertEquals("the read waits for the collector", 1, reads)
        assertEquals(1, queued.size)
        queued.removeAt(0)()
        assertEquals(2, reads)
    }

    @Test
    fun aRotationKeepsTheDraftWhileLeavingTheSectionDropsIt() = runTest {
        val settings = SettingsStore(FakeBackend(), this, { "u-me" }, { "UTC" })
        val section = app.semaphorechat.android.screens.SettingsSection.Notifications
        settings.open(section)
        settings.notifications.read()
        settings.notifications.change((settings.notifications.form.value as Load.Ready).value.values.copy(playSound = false))
        assertTrue((settings.notifications.form.value as Load.Ready).value.dirty)
        // The screen is disposed (a rotation): only hidden.
        settings.hide(section)
        settings.open(section)
        settings.notifications.read()
        assertTrue("the draft survived the rotation", (settings.notifications.form.value as Load.Ready).value.dirty)
        // The route is popped: the draft goes.
        settings.close(section)
        assertFalse((settings.notifications.form.value as Load.Ready).value.dirty)
    }

    // ----- sessions -------------------------------------------------------------------------------

    /** Sessions s2 and s3 have a listed device. */
    private class FakeListed(var answer: E2eeAnswer = E2eeAnswer.Taken) : ListedDevices {
        val calls = mutableListOf<String>()
        var gate: CompletableDeferred<Unit>? = null
        override fun deviceOf(sessionId: String) = "d-$sessionId".takeIf { sessionId != "s9" }
        override fun others() = listOf("d-s2", "d-s3")
        override suspend fun take(device: String): E2eeAnswer {
            calls += "take $device"
            gate?.await()
            return answer
        }

        override fun refetchSessions() { calls += "refetch" }
        override fun line(answer: E2eeAnswer) = "line"
        override fun stillMoving(device: String) = "moving"
        override fun signedOutStillListed(name: String) = "still listed $name"
        override val someStillListed = "some listed"
    }

    private fun TestScope.signOut(keys: FakeListed, backend: FakeBackend): SessionsStore {
        withSessions(backend)
        return SessionsStore(backend, this, devices = keys).also {
            it.open()
            it.read()
            it.askRevoke("s2")
            it.confirm()
            runCurrent()
        }
    }

    @Test
    fun aListedDeviceComesOffTheListWhichEndsItsSession() = runTest {
        val backend = FakeBackend()
        val keys = FakeListed()
        val store = signOut(keys, backend)
        assertEquals(listOf("take d-s2", "refetch"), keys.calls)
        assertTrue(backend.revoked.isEmpty())
        // Stored, not yet done: nothing says it is signed out, and the question is closed.
        assertNull(store.model.value.notice)
        assertNull(store.model.value.confirm)
    }

    @Test
    fun aDeviceThatCannotComeOffIsSignedOutAndSaidToBeListed() = runTest {
        val backend = FakeBackend()
        val store = signOut(FakeListed(E2eeAnswer.Failed), backend)
        assertEquals(listOf("s2"), backend.revoked)
        assertEquals("still listed Firefox", store.model.value.notice!!.text)
        assertFalse(store.model.value.notice!!.positive)
    }

    @Test
    fun anEntryThatStillHoldsOlderMessagesKeepsItsSession() = runTest {
        val backend = FakeBackend()
        val store = signOut(FakeListed(E2eeAnswer.StillMoving), backend)
        assertTrue(backend.revoked.isEmpty())
        assertEquals("moving", store.model.value.notice!!.text)
        assertNull(store.model.value.confirm)
    }

    @Test
    fun othersAreSaidToBeSignedOutOnlyOnceTheyAre() = runTest {
        val backend = FakeBackend()
        withSessions(backend)
        val keys = FakeListed(E2eeAnswer.Failed)
        keys.gate = CompletableDeferred()
        val store = SessionsStore(backend, this, devices = keys).also { it.open(); it.read() }
        store.askRevokeOthers()
        store.confirm()
        runCurrent()
        assertTrue("progress while devices come off", store.model.value.confirm!!.busy)
        assertNull(store.model.value.notice)
        backend.fails = true
        keys.gate!!.complete(Unit)
        runCurrent()
        assertNull(store.model.value.notice)
        assertNotNull(store.model.value.confirm!!.error)
    }

    @Test
    fun signingOutTheOthersTakesEveryDeviceOffFirst() = runTest {
        val backend = FakeBackend()
        withSessions(backend)
        val keys = FakeListed(E2eeAnswer.Failed)
        val store = SessionsStore(backend, this, devices = keys).also { it.open(); it.read() }
        store.askRevokeOthers()
        store.confirm()
        store.confirm()
        runCurrent()
        assertEquals(listOf("take d-s2", "take d-s3", "refetch"), keys.calls)
        assertEquals(1, backend.revokedOthers)
        assertEquals("some listed", store.model.value.notice!!.text)
    }


    @Test
    fun signingOutTheOthersCountsTheSessionsThatWereListed() = runTest {
        val backend = FakeBackend()
        withSessions(backend)
        // Core ended both before the server was asked to end the rest.
        backend.othersCount = 0u
        val keys = FakeListed()
        val store = SessionsStore(backend, this, devices = keys).also { it.open(); it.read() }
        store.askRevokeOthers()
        store.confirm()
        runCurrent()
        assertEquals("Signed out of 2 other devices", store.model.value.notice!!.text)
        assertEquals("refetch", keys.calls.last())
    }

    @Test
    fun theListIsReadAgainAlsoWhenTheRestCannotBeSignedOut() = runTest {
        val backend = FakeBackend()
        withSessions(backend)
        backend.fails = true
        val keys = FakeListed()
        val store = SessionsStore(backend, this, devices = keys).also { it.open(); it.read() }
        store.askRevokeOthers()
        store.confirm()
        runCurrent()
        assertNotNull(store.model.value.confirm!!.error)
        assertEquals("refetch", keys.calls.last())
    }

    private fun TestScope.sessions(backend: FakeBackend) =
        SessionsStore(backend, this, now = { 1_000_000L + 5 * 60_000 }).also { it.open() }

    private fun withSessions(backend: FakeBackend) {
        backend.sessionsView = SessionsView(
            LoadState.Ready,
            listOf(row("s1", "Pixel", current = true, ip = "10.0.0.1"), row("s2", "Firefox"), row("s3", null)),
            false,
        )
    }

    @Test
    fun theListNamesDevicesAgesAndAddressesAndMarksThisOne() = runTest {
        val backend = FakeBackend().also(::withSessions)
        val store = sessions(backend)
        assertEquals(Load.Loading, store.model.value.sessions)
        store.read()
        val items = (store.model.value.sessions as Load.Ready).value
        assertEquals(listOf("Pixel", "Firefox", "Unknown device"), items.map { it.name })
        assertEquals("Active 5 minutes ago · 10.0.0.1", items[0].detail)
        assertEquals("Active 5 minutes ago", items[1].detail)
        assertEquals(listOf(true, false, false), items.map { it.current })
    }

    @Test
    fun theSignInMethodsAreReadWithTheListAndForgottenWithTheSession() = runTest {
        val backend = FakeBackend().also(::withSessions)
        val store = sessions(backend)
        store.read()
        assertNull("no provider, nothing to show", store.model.value.signIn)
        val methods = SignInMethodsModel("Sign-in methods", Load.Loading, "Couldn't load")
        backend.methods = methods
        store.read()
        assertEquals(methods, store.model.value.signIn)
        store.reset()
        assertNull(store.model.value.signIn)
    }

    @Test
    fun coresSignInMethodsKeepTheirWordsAndTagOnlyAConnectedAccount() {
        val words = SignInWords("Methods", "Failed", "Provider", "Connected", "Change", "Caption", "No settings", "Remove link", "Code", "Hint")
        val view = SignInMethodsView(true, LoadState.Ready, "Set", "Not connected", false, null, "https://c.example/x")
        val content = (signInMethodsModel(view, words).content as Load.Ready).value
        assertNull(content.connected)
        assertEquals("https://c.example/x", content.changeUrl)
        val linked = signInMethodsModel(view.copy(connected = true, changeUrl = null, note = "Why"), words)
        assertEquals("Connected", (linked.content as Load.Ready).value.connected)
        assertEquals("Why", (linked.content as Load.Ready).value.note)
        assertEquals(Load.Loading, signInMethodsModel(view.copy(state = LoadState.Loading), words).content)
    }

    @Test
    fun aFailedLoadAndAnEmptyOneAreTold() = runTest {
        val backend = FakeBackend().apply { sessionsView = SessionsView(failed(), emptyList(), false) }
        val store = sessions(backend)
        store.read()
        assertTrue(store.model.value.sessions is Load.Failed)
        backend.sessionsView = SessionsView(LoadState.Loading, emptyList(), false)
        store.read()
        assertEquals(Load.Loading, store.model.value.sessions)
    }

    @Test
    fun revokingAsksFirstThenSignsTheDeviceOutAndSaysSo() = runTest {
        val backend = FakeBackend().also(::withSessions)
        val store = sessions(backend).also { it.read() }
        store.askRevoke("s2")
        assertEquals(SessionConfirm.One("s2", "Firefox"), store.model.value.confirm)
        assertTrue("nothing yet", backend.revoked.isEmpty())
        store.confirm()
        runCurrent()
        assertEquals(listOf("s2"), backend.revoked)
        assertNull(store.model.value.confirm)
        assertEquals("Signed out of Firefox", store.model.value.notice?.text)
        assertEquals(true, store.model.value.notice?.positive)
        store.dismissNotice()
        assertNull(store.model.value.notice)
    }

    @Test
    fun cancellingRevokesNothingAndThisDeviceCannotBeRevoked() = runTest {
        val backend = FakeBackend().also(::withSessions)
        val store = sessions(backend).also { it.read() }
        store.askRevoke("s1")
        assertNull("this device is signed out by Sign out, not here", store.model.value.confirm)
        store.askRevoke("nope")
        assertNull(store.model.value.confirm)
        store.askRevoke("s3")
        store.cancel()
        assertNull(store.model.value.confirm)
        assertTrue(backend.revoked.isEmpty())
    }

    @Test
    fun aFailedRevokeStaysInItsQuestionForTheSameButtonToRetry() = runTest {
        val backend = FakeBackend().also(::withSessions).apply { fails = true }
        val store = sessions(backend).also { it.read() }
        store.askRevoke("s2")
        store.confirm()
        runCurrent()
        val confirm = store.model.value.confirm as SessionConfirm.One
        assertEquals("Couldn't sign out of Firefox. Try again.", confirm.error)
        assertFalse(confirm.busy)
        assertNull(store.model.value.notice)
        backend.fails = false
        store.confirm()
        runCurrent()
        assertEquals(listOf("s2"), backend.revoked)
        assertNull(store.model.value.confirm)
    }

    @Test
    fun theQuestionCannotBeWithdrawnWhileTheRequestIsOnItsWay() = runTest {
        val backend = FakeBackend().also(::withSessions).apply { gate = CompletableDeferred() }
        val store = sessions(backend).also { it.read() }
        store.askRevoke("s2")
        store.confirm()
        runCurrent()
        assertTrue(store.model.value.confirm!!.busy)
        store.cancel()
        store.askRevoke("s3")
        store.confirm()
        assertEquals(SessionConfirm.One("s2", "Firefox", busy = true), store.model.value.confirm)
        backend.gate!!.complete(Unit)
        runCurrent()
        assertEquals(listOf("s2"), backend.revoked)
    }

    @Test
    fun signingOutTheOthersCountsThemAsksAndReportsWhatCoreSays() = runTest {
        val backend = FakeBackend().also(::withSessions)
        val store = sessions(backend).also { it.read() }
        store.askRevokeOthers()
        assertEquals(SessionConfirm.Others(2), store.model.value.confirm)
        store.confirm()
        runCurrent()
        assertEquals(1, backend.revokedOthers)
        assertEquals("Signed out of 2 other devices", store.model.value.notice?.text)
        backend.othersCount = 1u
        store.askRevokeOthers()
        store.confirm()
        runCurrent()
        assertEquals("Signed out of 1 other device", store.model.value.notice?.text)
    }

    @Test
    fun withNoOtherDeviceThereIsNothingToAsk() = runTest {
        val backend = FakeBackend().apply { sessionsView = SessionsView(LoadState.Ready, listOf(row("s1", "Pixel", current = true)), false) }
        val store = sessions(backend).also { it.read() }
        store.askRevokeOthers()
        assertNull(store.model.value.confirm)
    }

    @Test
    fun aFailedSignOutOfTheOthersKeepsTheQuestionWithTheWebsWords() = runTest {
        val backend = FakeBackend().also(::withSessions).apply { fails = true }
        val store = sessions(backend).also { it.read() }
        store.askRevokeOthers()
        store.confirm()
        runCurrent()
        assertEquals(SettingsText.OTHERS_FAILED, store.model.value.confirm?.error)
    }

    @Test
    fun theReadAfterARevokeWaitsForTheCollector() = runTest {
        val fake = FakeBackend().also(::withSessions)
        var reads = 0
        val backend = object : SettingsBackend by fake {
            override fun sessions(): SessionsView {
                reads++
                return fake.sessionsView
            }
        }
        val queued = mutableListOf<() -> Unit>()
        val store = SessionsStore(backend, this, onCollector = { queued += it }).also { it.open(); it.read() }
        assertEquals(1, reads)
        store.askRevoke("s2")
        store.confirm()
        runCurrent()
        assertEquals("the read waits for the collector", 1, reads)
        assertEquals(1, queued.size)
        queued.removeAt(0)()
        assertEquals(2, reads)
    }

    @Test
    fun aReadThatFinishesAfterTheSectionHiddenPublishesNothing() = runTest {
        val fake = FakeBackend().also(::withSessions)
        lateinit var store: SessionsStore
        val backend = object : SettingsBackend by fake {
            override fun sessions(): SessionsView {
                // Hidden while core's list was being read (a rotation mid-read).
                store.hide()
                return fake.sessionsView
            }
        }
        store = SessionsStore(backend, this).also { it.open() }
        store.read()
        assertEquals(Load.Loading, store.model.value.sessions)
    }

    // ----- profile --------------------------------------------------------------------------------

    private fun TestScope.profileStore(backend: FakeBackend) =
        ProfileEditStore(backend, this, meId = { "u-me" }).also { it.open(); it.read() }

    private fun ProfileEditStore.ready(): ProfileForm = (form.value as Load.Ready).value

    @Test
    fun theFormStartsFromYourProfileWithTheUsernameWhenThereIsNoDisplayName() = runTest {
        val backend = FakeBackend().apply { profileView = ProfileView(LoadState.Ready, aProfile(name = null, status = "Busy", bio = "Hi", avatar = "f1")) }
        val store = profileStore(backend)
        assertEquals("alex", store.ready().draft.displayName)
        assertEquals("Busy", store.ready().draft.status)
        assertEquals("Hi", store.ready().draft.bio)
        assertTrue(store.ready().avatar.saved)
        assertFalse(store.ready().banner.saved)
        assertFalse(store.ready().dirty)
    }

    @Test
    fun aFailedProfileLoadIsTold() = runTest {
        val backend = FakeBackend().apply { profileView = ProfileView(failed(), null) }
        val store = profileStore(backend)
        assertTrue(store.form.value is Load.Failed)
    }

    @Test
    fun editingCountsChangesAndPuttingTheOldTextBackIsNotAChange() = runTest {
        val store = profileStore(FakeBackend())
        store.change(ProfileField.Status, "Away")
        store.change(ProfileField.Bio, "About")
        assertEquals(2, store.ready().changes)
        store.change(ProfileField.Status, "")
        assertEquals(1, store.ready().changes)
        store.discard()
        assertFalse(store.ready().dirty)
        assertEquals("", store.ready().draft.bio)
    }

    @Test
    fun errorsAppearOnlyOnceSaveWasPressedAndBlockIt() = runTest {
        val backend = FakeBackend()
        val store = profileStore(backend)
        store.change(ProfileField.DisplayName, "   ")
        assertTrue("not before Save", store.ready().errors.isEmpty())
        store.save()
        runCurrent()
        assertEquals("Enter a display name.", store.ready().errors[ProfileField.DisplayName])
        assertTrue(backend.profilePatches.isEmpty())
        store.change(ProfileField.DisplayName, "Alex R")
        assertTrue(store.ready().errors.isEmpty())
    }

    @Test
    fun saveSendsOnlyWhatChangedWithTheNameTrimmedAndThenDropsTheDraft() = runTest {
        val backend = FakeBackend().apply { profileView = ProfileView(LoadState.Ready, aProfile(status = "Busy")) }
        val store = profileStore(backend)
        store.change(ProfileField.DisplayName, "  Alex R  ")
        store.change(ProfileField.Bio, "New bio")
        store.save()
        runCurrent()
        val patch = backend.profilePatches.single()
        assertEquals("Alex R", patch.displayName)
        assertEquals("New bio", patch.bio)
        assertNull("status did not change", patch.status)
        assertNull(patch.avatar)
        assertNull(patch.banner)
        assertFalse(store.ready().dirty)
        assertEquals(SettingsText.PROFILE_SAVED, store.ready().notice?.text)
    }

    @Test
    fun theReadAfterAProfileSaveWaitsForTheCollector() = runTest {
        val fake = FakeBackend()
        var reads = 0
        val backend = object : SettingsBackend by fake {
            override fun profile(userId: String): ProfileView {
                reads++
                return fake.profileView
            }
        }
        val queued = mutableListOf<() -> Unit>()
        val store = ProfileEditStore(backend, this, { "u-me" }, { queued += it }).also { it.open(); it.read() }
        assertEquals(1, reads)
        store.change(ProfileField.Status, "Away")
        store.save()
        runCurrent()
        assertEquals("the read waits for the collector", 1, reads)
        assertEquals(1, queued.size)
        queued.removeAt(0)()
        assertEquals(2, reads)
    }

    @Test
    fun clearingTheStatusSendsAnEmptyOneWhichClearsIt() = runTest {
        val backend = FakeBackend().apply { profileView = ProfileView(LoadState.Ready, aProfile(status = "Busy")) }
        val store = profileStore(backend)
        store.change(ProfileField.Status, "")
        store.save()
        runCurrent()
        assertEquals("", backend.profilePatches.single().status)
    }

    @Test
    fun aFailedSaveKeepsTheDraftAndSaysSo() = runTest {
        val backend = FakeBackend().apply { fails = true }
        val store = profileStore(backend)
        store.change(ProfileField.Status, "Away")
        store.save()
        runCurrent()
        assertEquals(SettingsText.PROFILE_SAVE_FAILED, store.ready().saveError)
        assertTrue(store.ready().dirty)
        assertFalse(store.ready().saving)
        store.change(ProfileField.Status, "Away!")
        assertNull("the next edit clears it", store.ready().saveError)
    }

    @Test
    fun aRemovedPictureIsSentAsARemovalOnlyWhenOneIsSaved() = runTest {
        val backend = FakeBackend().apply { profileView = ProfileView(LoadState.Ready, aProfile(avatar = "f1")) }
        val store = profileStore(backend)
        store.remove(Picture.Avatar)
        assertEquals(PictureKind.Remove, store.ready().avatar.kind)
        store.remove(Picture.Banner)
        assertEquals("nothing to remove", PictureKind.Keep, store.ready().banner.kind)
        store.save()
        runCurrent()
        val patch = backend.profilePatches.single()
        assertEquals(ImageChange.Remove, patch.avatar)
        assertNull(patch.banner)
    }

    @Test
    fun aPickedPictureUploadsItsBytesOnSaveAndDroppingItNeedsNoSavedOne() = runTest {
        val backend = FakeBackend()
        val store = profileStore(backend)
        assertNull(store.pick(Picture.Banner, picked("wide.jpg", "image/jpeg", 5000, byteArrayOf(9, 8))))
        assertEquals("wide.jpg", store.ready().banner.fileName)
        store.remove(Picture.Banner)
        assertEquals("no saved banner: dropping the pick is all it takes", PictureKind.Keep, store.ready().banner.kind)
        assertFalse(store.ready().dirty)
        store.pick(Picture.Banner, picked("wide.jpg", "image/jpeg", 5000, byteArrayOf(9, 8)))
        store.save()
        settle("the picture uploaded") { backend.profilePatches.isNotEmpty() }
        val set = backend.profilePatches.single().banner as ImageChange.Set
        assertEquals("wide.jpg", set.file.name)
        assertEquals("image/jpeg", set.file.mimeType)
        assertEquals(listOf<Byte>(9, 8), set.file.bytes.toList())
    }

    @Test
    fun thePreviewDrawsTheSavedAvatar() = runTest {
        val backend = FakeBackend().apply { profileView = ProfileView(LoadState.Ready, aProfile(avatar = "f-ava")) }
        assertEquals("f-ava", profileStore(backend).ready().avatarFileId)
        val none = FakeBackend().apply { profileView = ProfileView(LoadState.Ready, aProfile(avatar = null)) }
        assertNull(profileStore(none).ready().avatarFileId)
    }

    @Test
    fun aPickedAvatarShowsInThePreviewUntilItIsRemovedOrDiscarded() = runTest {
        val backend = FakeBackend().apply { profileView = ProfileView(LoadState.Ready, aProfile(avatar = "f-ava")) }
        val image = java.lang.reflect.Proxy.newProxyInstance(
            ImageBitmap::class.java.classLoader,
            arrayOf(ImageBitmap::class.java),
        ) { _, _, _ -> null } as ImageBitmap
        val decoded = mutableListOf<String>()
        val store = ProfileEditStore(backend, this, meId = { "u-me" }, previewOf = { decoded += it.name; image }).also { it.open(); it.read() }
        store.pick(Picture.Avatar, picked(name = "new.png"))
        settle("the preview to decode") { store.ready().pickedAvatar != null }
        assertSame(image, store.ready().pickedAvatar)
        assertEquals(listOf("new.png"), decoded)
        // The banner has no preview of its own.
        store.pick(Picture.Banner, picked(name = "banner.png"))
        runCurrent()
        assertEquals(listOf("new.png"), decoded)
        store.remove(Picture.Avatar)
        assertNull("removed: the preview shows initials", store.ready().pickedAvatar)
        store.pick(Picture.Avatar, picked(name = "again.png"))
        settle("the second preview") { store.ready().pickedAvatar != null }
        store.discard()
        assertNull("discarded: back to the saved picture", store.ready().pickedAvatar)
        assertEquals("f-ava", store.ready().avatarFileId)
    }

    @Test
    fun aPictureTheRulesRefuseChangesNothingAndSaysWhy() = runTest {
        val store = profileStore(FakeBackend())
        assertEquals("Pick a JPEG, PNG, GIF or WebP image.", store.pick(Picture.Avatar, picked(mime = "image/heic")))
        assertEquals("Pick a JPEG, PNG, GIF or WebP image.", store.ready().avatarProblem)
        assertFalse(store.ready().dirty)
        assertEquals("Pick an image of 10 MB or less.", store.pick(Picture.Banner, picked(size = 11L * 1024 * 1024)))
        assertEquals("Pick an image of 10 MB or less.", store.ready().bannerProblem)
        assertNull(store.pick(Picture.Avatar, picked()))
        assertNull("a good pick clears the problem", store.ready().avatarProblem)
    }

    @Test
    fun aPictureThatCannotBeReadFailsTheSaveWithItsOwnWords() = runTest {
        val backend = FakeBackend()
        val store = profileStore(backend)
        store.pick(Picture.Avatar, PickedFile("a.png", 1, "image/png") { throw UnreadableFile("a.png") })
        store.save()
        settle("the read to fail") { store.ready().saveError != null }
        assertEquals("Couldn't read that picture. Pick it again.", store.ready().saveError)
        assertTrue(backend.profilePatches.isEmpty())
        assertTrue(store.ready().dirty)
    }

    @Test
    fun theUploadInProgressIsShownWhileSaving() = runTest {
        val backend = FakeBackend()
        val store = profileStore(backend)
        store.change(ProfileField.Status, "x")
        backend.gate = CompletableDeferred()
        backend.edit = ProfileEditView(true, uniffi.semaphore.ProfileUpload(uniffi.semaphore.ProfileImage.AVATAR, uniffi.semaphore.UploadView(1uL, "a", 10uL, 5uL, null)), null)
        store.save()
        runCurrent()
        store.read()
        assertEquals("Uploading your avatar…", store.ready().uploading)
        assertTrue(store.ready().saving)
        backend.gate!!.complete(Unit)
        runCurrent()
        assertNull(store.ready().uploading)
    }

    @Test
    fun aFieldBeingEditedKeepsItsTextWhenAnotherDeviceChangesTheProfile() = runTest {
        val backend = FakeBackend()
        val store = profileStore(backend)
        store.change(ProfileField.Status, "mine")
        backend.profileView = ProfileView(LoadState.Ready, aProfile(status = "theirs", bio = "their bio"))
        store.read()
        assertEquals("mine", store.ready().draft.status)
        assertEquals("their bio", store.ready().draft.bio)
    }

    @Test
    fun flagMarksOnlyARealDraft() = runTest {
        val store = profileStore(FakeBackend())
        store.flag()
        assertFalse(store.ready().flagged)
        store.change(ProfileField.Bio, "x")
        store.flag()
        assertTrue(store.ready().flagged)
    }

    @Test
    fun textChangesCompareAgainstTheFirstEditsBase() {
        val saved = app.semaphorechat.android.screens.ProfileDraft("Alex", "s", "b")
        assertTrue(textChanges(saved, saved).isEmpty())
        assertEquals(mapOf(ProfileField.Bio to "c"), textChanges(saved, saved.copy(bio = "c")))
        // Another device changed the status to "s2" meanwhile; this draft started from "s".
        val now = saved.copy(status = "s2")
        assertEquals(mapOf(ProfileField.Status to "s2"), textChanges(now, now.copy(status = "s2"), mapOf(ProfileField.Status to "s")))
    }

    // ----- appearance -----------------------------------------------------------------------------

    @Test
    fun theAppearanceModelFollowsTheSystemOnlyWhenAsked() {
        val dark = anAppearance(match = true, mode = ThemeMode.DARK)
        assertEquals(ModeChoice.Light, appearanceModel(AppearanceView(LoadState.Ready, dark), systemDark = false).mode)
        assertEquals(ModeChoice.Dark, appearanceModel(AppearanceView(LoadState.Ready, dark), systemDark = true).mode)
        val fixed = anAppearance(mode = ThemeMode.LIGHT)
        assertEquals(ModeChoice.Light, appearanceModel(AppearanceView(LoadState.Ready, fixed), systemDark = true).mode)
        assertEquals("#8e75ff", appearanceModel(AppearanceView(LoadState.Ready, fixed), false).colourHex)
        assertEquals(IntensityChoice.Minimal, appearanceModel(AppearanceView(LoadState.Ready, fixed), false).intensity)
    }

    private fun themed(mode: ThemeMode = ThemeMode.DARK, match: Boolean = false) = anAppearance(match = match, mode = mode).copy(
        themes = ThemeSettings(
            dark = null,
            light = null,
            customBase = Rgb(0x8Eu, 0x75u, 0xFFu),
            customIntensity = ThemeIntensity.MINIMAL,
            customDark = null,
            customLight = null,
        ),
    )

    @Test
    fun aReadStillOnItsWayOrFailedShowsAsSuch() {
        fun load(state: LoadState) = appearanceModel(AppearanceView(state, anAppearance()), systemDark = true).load
        assertEquals(AppearanceLoad.Loading, load(LoadState.Loading))
        assertEquals(AppearanceLoad.Failed, load(LoadState.Failed(ErrorView("UNAVAILABLE", "down", true, null))))
        assertEquals(AppearanceLoad.Ready, load(LoadState.Ready))
    }

    @Test
    fun theChosenModesGridIsOnTop() {
        fun order(match: Boolean, chosen: ModeChoice?, mode: ThemeMode = ThemeMode.DARK) =
            appearanceModel(AppearanceView(LoadState.Ready, themed(mode, match)), systemDark = false, chosen = chosen)
                .themes!!.grids.map { it.mode }
        val darkFirst = listOf(ModeChoice.Dark, ModeChoice.Light)
        val lightFirst = listOf(ModeChoice.Light, ModeChoice.Dark)
        assertEquals(darkFirst, order(match = false, chosen = null))
        assertEquals(lightFirst, order(match = false, chosen = null, mode = ThemeMode.LIGHT))
        assertEquals(lightFirst, order(match = false, chosen = ModeChoice.Light))
        // Following the system (light here), the mode shown leads whatever was chosen.
        assertEquals(lightFirst, order(match = true, chosen = ModeChoice.Dark))
    }

    @Test
    fun aFailedReadIsTriedAgain() = runTest {
        val backend = FakeBackend()
        AppearanceSettings(backend, this).retryRead()
        assertEquals(1, backend.appearanceReads)
    }

    @Test
    fun aCustomControlSendsOnlyAChange() = runTest {
        val backend = FakeBackend()
        backend.appearanceView = AppearanceView(LoadState.Ready, themed())
        val store = AppearanceSettings(backend, this)
        val look = appearanceModel(backend.appearanceView, systemDark = true).themes!!.grids.first().custom!!
        store.changeCustom(ModeChoice.Dark, CustomChange.Background(look.background))
        store.changeCustom(ModeChoice.Dark, CustomChange.Accent(look.accent))
        store.changeCustom(ModeChoice.Dark, CustomChange.Strength(look.strength))
        store.changeCustom(ModeChoice.Dark, CustomChange.Shade(look.shade))
        runCurrent()
        assertEquals(emptyList<AppearancePatch>(), backend.appearancePatches)
        store.changeCustom(ModeChoice.Dark, CustomChange.Accent("#ff0000"))
        runCurrent()
        assertEquals(1, backend.appearancePatches.size)
    }

    @Test
    fun colourHexRoundTrips() {
        assertEquals("#0d9488", parseRgb("#0D9488")!!.toHex())
        assertEquals("#000000", parseRgb(" #000000 ")!!.toHex())
        assertNull(parseRgb("0d9488"))
        assertNull(parseRgb("#12345"))
        assertNull(parseRgb("#12345g"))
    }

    @Test
    fun everyAppearanceChangeIsSentAtOnceWithOnlyItsField() = runTest {
        val backend = FakeBackend()
        val settings = AppearanceSettings(backend, this)
        settings.setMode(ModeChoice.Light)
        settings.setMatchSystem(true)
        settings.setIntensity(IntensityChoice.Vibrant)
        settings.setColour("#06b6d4")
        settings.setColour("not a colour")
        runCurrent()
        val patches = backend.appearancePatches
        assertEquals(4, patches.size)
        assertEquals(ThemeMode.LIGHT, patches[0].mode)
        assertNull(patches[0].base)
        assertEquals(true, patches[1].matchSystem)
        assertNull(patches[1].mode)
        assertEquals(ThemeIntensity.VIBRANT, patches[2].intensity)
        assertEquals(Rgb(0x06u, 0xb6u, 0xd4u), patches[3].base)
    }

    @Test
    fun aRefusedAppearanceChangeDoesNotCrash() = runTest {
        val backend = FakeBackend().apply { fails = true }
        AppearanceSettings(backend, this).setMode(ModeChoice.Dark)
        runCurrent()
        assertTrue(backend.appearancePatches.isEmpty())
    }

    // ----- sign out -------------------------------------------------------------------------------

    @Test
    fun signOutAsksThenSignsOutAndTellsTheAppItWasDeliberate() = runTest {
        val backend = FakeBackend()
        val events = mutableListOf<String>()
        val store = SignOutStore(backend, this, onSigningOut = { events += "signing" }, onFailed = { events += "failed" })
        assertEquals(SignOutPhase.Idle, store.phase.value)
        store.ask()
        assertEquals(SignOutPhase.Confirming, store.phase.value)
        store.cancel()
        assertEquals(SignOutPhase.Idle, store.phase.value)
        assertEquals(0, backend.signedOut)
        store.ask()
        store.confirm()
        runCurrent()
        assertEquals(1, backend.signedOut)
        assertEquals(listOf("signing"), events)
        assertEquals(SignOutPhase.Idle, store.phase.value)
    }

    @Test
    fun aFailedSignOutStaysInTheDialogAndForgetsItWasDeliberate() = runTest {
        val backend = FakeBackend().apply { fails = true }
        val events = mutableListOf<String>()
        val store = SignOutStore(backend, this, onSigningOut = { events += "signing" }, onFailed = { events += "failed" })
        store.ask()
        store.confirm()
        runCurrent()
        assertEquals(SignOutPhase.Failed(SettingsText.SIGN_OUT_FAILED), store.phase.value)
        assertEquals(listOf("signing", "failed"), events)
        backend.fails = false
        store.confirm()
        runCurrent()
        assertEquals(SignOutPhase.Idle, store.phase.value)
    }

    @Test
    fun theDialogCannotBeCancelledOrRepeatedWhileSigningOut() = runTest {
        val backend = FakeBackend().apply { gate = CompletableDeferred() }
        val store = SignOutStore(backend, this)
        store.ask()
        store.confirm()
        runCurrent()
        assertEquals(SignOutPhase.Working, store.phase.value)
        store.cancel()
        store.ask()
        store.confirm()
        assertEquals(SignOutPhase.Working, store.phase.value)
        backend.gate!!.complete(Unit)
        runCurrent()
        assertEquals(1, backend.signedOut)
    }

    // ----- the whole ------------------------------------------------------------------------------

    @Test
    fun onlyTheSectionsShownAreReadAndOnlyWhenTheirViewChanged() = runTest {
        var reads = 0
        val backend = object : SettingsBackend by FakeBackend() {
            override fun notificationSettings(): NotificationSettingsView {
                reads++
                return NotificationSettingsView(LoadState.Ready, aSettings())
            }
        }
        val store = SettingsStore(backend, this, { "u-me" }, { "UTC" })
        store.refresh(emptySet(), requested = true)
        assertEquals("nothing is shown", 0, reads)
        store.open(app.semaphorechat.android.screens.SettingsSection.Notifications)
        store.refresh(setOf(uniffi.semaphore.ViewKey.Sessions), requested = false)
        assertEquals("another view changed", 0, reads)
        store.refresh(setOf(uniffi.semaphore.ViewKey.NotificationSettings), requested = false)
        assertEquals(1, reads)
        store.refresh(emptySet(), requested = true)
        assertEquals(2, reads)
        store.close(app.semaphorechat.android.screens.SettingsSection.Notifications)
        store.refresh(emptySet(), requested = true)
        assertEquals("closed again", 2, reads)
        assertNotNull(store.notifications.form.value)
    }
}
