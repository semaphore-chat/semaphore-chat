// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelLevel
import app.semaphorechat.android.screens.IntensityChoice
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.CustomChange
import app.semaphorechat.android.screens.ModeChoice
import app.semaphorechat.android.screens.ProfileField
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SessionConfirm
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.SignOutPhase
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.NotifyLevel
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * Settings (AppModel, the settings stores and CoreStore over the generated bindings and a host
 * build of libsemaphore_mobile.so) against semaphore-fake-server's showcase, as the screens drive
 * them: a notification setting saved and read back from the server, another device's session
 * revoked after its question, the display name edited, the theme switching at once, and a
 * deliberate sign-out that leaves no "session ended" notice. native/scripts/android.sh passes the
 * fake server.
 */
class SettingsFlowJvmTest {
    private companion object {
        const val OTHER_ID = "7b8a3f10-0000-4000-8000-0000000000a1"
    }

    private val server: String? = System.getProperty("semaphore.fakeServer")

    private class MemorySecrets : SecretStore {
        val values = ConcurrentHashMap<String, String>()
        override fun load(key: String): String? = values[key]
        override fun save(key: String, value: String) {
            values[key] = value
        }
        override fun delete(key: String) {
            values.remove(key)
        }
    }

    private class MemoryLastCommunity : LastCommunity {
        val values = ConcurrentHashMap<String, String>()
        override fun get(server: String): String? = values[server]
        override fun set(server: String, communityId: String) {
            values[server] = communityId
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private val timeoutMs: Long = 60_000

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (true) {
            if (condition()) break
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(50)
        }
    }

    /** The fake server's control API over plain HTTP. */
    private fun control(server: String, name: String, json: String) {
        val connection = java.net.URL("$server/__control/$name").openConnection() as java.net.HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write(json.toByteArray()) }
        check(connection.responseCode == 200) { "the fake server refused $name: ${connection.responseCode}" }
        connection.inputStream.close()
    }

    /**
     * The Robolectric tests load their own copy of the bindings in a sandbox, and the push test
     * calls `fromPushPayload` there: that classloader's `UniffiLib` init re-points core's callback
     * vtables at its handle maps. Point them back at this classloader's before a host is built, or
     * core's events and clock calls die with "Invalid handle" and nothing ever arrives.
     */
    private fun reclaimCallbacks() {
        uniffi.semaphore.uniffiCallbackInterfaceCoreListener.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceKeepAwakeHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceMediaEngineHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceWallClock.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore_mobile.uniffiCallbackInterfaceSecretStore.register(uniffi.semaphore_mobile.UniffiLib)
    }

    private fun host(device: String) = runBlocking {
        val pipe = EventPipe()
        reclaimCallbacks()
        pipe to start(
            MobileConfig(Files.createTempDirectory("semaphore-settings").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", device, "0.0.0"),
            MemorySecrets(),
            Clock,
            pipe,
            null,
        )
    }

    /** Named themes and a custom look, through the same store the page uses. */
    private fun themes(url: String, store: CoreStore, appearance: AppearanceSettings) {
        val dark = ModeChoice.Dark
        fun settings() = checkNotNull(store.appearance.value.themes) { "the fake server knows themes" }
        appearance.pickTheme(dark, "northern-lights")
        until("the theme picked") { settings().dark == "northern-lights" }
        assertEquals(uniffi.semaphore.ThemeMode.DARK, store.appearance.value.mode)
        val picks = picksOf(store.appearance.value)
        assertTrue("its gradient frame", picks.dark.frame != picks.dark.frameEnd)

        appearance.startFromTheme(dark)
        until("the copy") { settings().dark == null && settings().customDark != null }
        appearance.changeCustom(dark, CustomChange.Accent("#ff0000"))
        until("the accent") { settings().customDark?.accent?.toHex() == "#ff0000" }
        appearance.changeCustom(dark, CustomChange.Strength("500"))
        until("the strength") { settings().customDark?.tintHundredths?.toInt() == 500 }
        appearance.changeCustom(dark, CustomChange.Shade("deep"))
        until("the shade") { settings().customDark?.shade == "deep" }
        appearance.resetCustom(dark)
        until("the reset") { settings().customDark == null }

        // The saves before this one are answered, so the fault below is this pick's.
        control(url, "idle", "{}")
        control(url, "fail_route", """{"operationId":"AppearanceSettingsController_updateSettings","status":500,"code":"INTERNAL"}""")
        appearance.pickTheme(dark, "ember")
        until("the failed save") { store.appearanceView.value.saveFailed }
        assertEquals("a refused pick stays on screen", "ember", settings().dark)
        appearance.retrySave()
        until("the retried save") { !store.appearanceView.value.saveFailed }
        assertEquals("ember", settings().dark)
    }

    @Test
    fun settingsEndToEnd() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val (pipe, host) = host("JVM settings test")
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val core = host.core()
        val store = CoreStore(core, scope, pipe.events)
        val model = AppModel(core, store, scope, MemoryLastCommunity(), host.lastServer())
        try {
            // Another device is signed in too (the fake server's control), so the list has two.
            control(url, "add_session", """{"deviceName":"Other phone","ipAddress":"203.0.113.9","id":"$OTHER_ID"}""")
            runBlocking { core.signIn(url, "me", "pw") }
            try {
                until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }
            } catch (stuck: IllegalStateException) {
                throw IllegalStateException(
                    "${stuck.message}: core.session()=${core.session()} store.session=${store.session.value} " +
                        "core.communities()=${core.communities().size} store.communities=${store.communities.value} " +
                        "stack=${model.navigator.stack.value}",
                    stuck,
                )
            }

            // The sheet's Settings opens the list over the Lounge; a section opens over the list.
            model.openSettings()
            assertEquals(Route.Settings(), model.navigator.top)
            model.openSettingsSection(SettingsSection.Notifications)

            // Notifications: a change is a draft until Save, then the server has it.
            val settings = store.settings
            settings.open(SettingsSection.Notifications)
            until("the notification settings") { settings.notifications.form.value is Load.Ready }
            val before = (settings.notifications.form.value as Load.Ready).value
            assertFalse(before.dirty)
            val target = if (before.values.channelLevel == ChannelLevel.All) ChannelLevel.Nothing else ChannelLevel.All
            settings.notifications.change(before.values.copy(channelLevel = target))
            assertEquals(1, (settings.notifications.form.value as Load.Ready).value.changes)
            settings.notifications.save()
            until("the notification settings saved") {
                val form = (settings.notifications.form.value as? Load.Ready)?.value
                form != null && !form.dirty && !form.saving && form.notice != null
            }
            val wanted = if (target == ChannelLevel.All) NotifyLevel.ALL else NotifyLevel.MUTED
            assertEquals(wanted, core.notificationSettings().settings.defaultLevel)
            settings.close(SettingsSection.Notifications)

            // Sessions: this device and the other; revoking asks first and only then signs it out.
            model.back()
            model.openSettingsSection(SettingsSection.Sessions)
            settings.open(SettingsSection.Sessions)
            // The fake server is shared with the other JVM tests, whose devices are in the list too.
            fun listed() = (settings.sessions.model.value.sessions as? Load.Ready)?.value.orEmpty()
            try {
                until("this device and the other phone") {
                    listed().any { it.id == OTHER_ID } && listed().any { it.current }
                }
            } catch (stuck: IllegalStateException) {
                val view = core.sessions()
                throw IllegalStateException("${stuck.message}: ${view.state} ${view.sessions.map { it.deviceName + if (it.isCurrent) "*" else "" }} model=${settings.sessions.model.value.sessions::class.simpleName}")
            }
            val items = listed()
            assertEquals(1, items.count { it.current })
            val other = items.first { it.id == OTHER_ID }
            assertFalse(other.current)
            assertEquals("Other phone", other.name)
            assertTrue(other.detail.endsWith("203.0.113.9"))
            val countBefore = core.sessions().sessions.size
            settings.sessions.askRevoke(other.id)
            assertEquals(SessionConfirm.One(other.id, "Other phone"), settings.sessions.model.value.confirm)
            assertEquals("asking changes nothing", countBefore, core.sessions().sessions.size)
            settings.sessions.confirm()
            until("the revoke answered") {
                val confirm = settings.sessions.model.value.confirm
                confirm == null || confirm.error != null
            }
            assertNull("the revoke failed: ${settings.sessions.model.value.confirm}", settings.sessions.model.value.confirm)
            until("the other session gone") { listed().none { it.id == OTHER_ID } && listed().any { it.current } }
            until("the notice") { settings.sessions.model.value.notice?.text == "Signed out of Other phone" }
            assertNull(settings.sessions.model.value.confirm)
            settings.close(SettingsSection.Sessions)

            // Profile: the display name, saved and read back.
            model.back()
            model.openSettingsSection(SettingsSection.Profile)
            settings.open(SettingsSection.Profile)
            until("the profile form") { settings.profile.form.value is Load.Ready }
            settings.profile.change(ProfileField.DisplayName, "Alex Renamed")
            settings.profile.change(ProfileField.Status, "Out for lunch")
            assertEquals(2, (settings.profile.form.value as Load.Ready).value.changes)
            settings.profile.save()
            until("the profile saved") {
                val form = (settings.profile.form.value as? Load.Ready)?.value
                form != null && !form.dirty && !form.saving && form.notice != null
            }
            val me = (store.session.value as uniffi.semaphore.SessionState.SignedIn).me
            val profile = core.profile(me.id).profile
            assertNotNull(profile)
            assertEquals("Alex Renamed", profile!!.user.displayName)
            assertEquals("Out for lunch", profile.status)
            settings.close(SettingsSection.Profile)

            // Appearance: the theme follows at once, with no draft and no bar.
            val dark = core.appearance().appearance.mode
            val flipped = if (dark == uniffi.semaphore.ThemeMode.DARK) ModeChoice.Light else ModeChoice.Dark
            settings.appearance.setMode(flipped)
            until("the theme switching") { store.appearance.value.mode != dark }
            settings.appearance.setIntensity(IntensityChoice.Vibrant)
            until("the intensity") { store.appearance.value.intensity == uniffi.semaphore.ThemeIntensity.VIBRANT }
            settings.appearance.setColour("#06b6d4")
            until("the colour") { store.appearance.value.base.toHex() == "#06b6d4" }

            themes(url, store, settings.appearance)

            // Sign out: asked first; then the session ends with no "session ended" notice.
            model.signOut.ask()
            assertEquals(SignOutPhase.Confirming, model.signOut.phase.value)
            model.signOut.confirm()
            until("sign-in after signing out") { model.navigator.top == Route.SignIn || model.navigator.top == Route.Connect }
            until("the dialog closed") { model.signOut.phase.value == SignOutPhase.Idle }
            val notice = model.signIn.value?.notice ?: model.connect.value.notice
            assertNull("a deliberate sign-out says nothing about an ended session", notice)
            assertTrue(store.session.value !is uniffi.semaphore.SessionState.SignedIn)
        } finally {
            // Also what keeps the host reachable: collected, it frees the callbacks the core calls.
            assertTrue(host.flush(2_000u))
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }
}
