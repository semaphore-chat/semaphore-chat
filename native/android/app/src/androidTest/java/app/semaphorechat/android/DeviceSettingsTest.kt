// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.app.ActivityOptions
import android.app.NotificationManager
import android.os.Build
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import app.semaphorechat.android.screens.LoungeTags
import app.semaphorechat.android.screens.LoungeText
import app.semaphorechat.android.screens.SettingsTags
import app.semaphorechat.android.screens.SettingsText
import app.semaphorechat.android.screens.SignInText
import androidx.compose.ui.test.hasTestTag
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsSection
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Settings on the emulator, through the real activity and screens against the fake server
 * native/scripts/android-device-test.sh runs: the "All communities" sheet's Settings row opens the
 * list, Appearance switches the theme live, Back returns, and Sign out asks first and then lands
 * on sign-in.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceSettingsTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val arguments = InstrumentationRegistry.getArguments()
    private val manager = context.getSystemService(NotificationManager::class.java)

    @Before
    fun initNativeLib() {
        NativeLib.init(context)
    }

    private fun argument(name: String): String {
        val value = arguments.getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    private fun waitFor(matcher: SemanticsMatcher, timeoutMs: Long = DeviceSignIn.timeoutMs) {
        DeviceUi.waitUntilAtLeastOneExists(compose, matcher, timeoutMs)
    }

    private fun until(what: String, timeoutMs: Long = DeviceSignIn.timeoutMs, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            if (System.nanoTime() >= deadline) throw DeviceUi.timedOut(compose, "timed out waiting for $what")
            Thread.sleep(50)
        }
    }

    private fun activitiesIn(stage: Stage): Int {
        var count = 0
        instrumentation.runOnMainSync { count = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(stage).size }
        return count
    }

    /** A signed-in app on a clean slate: [block] drives it; the activity, service and core are torn down after. */
    private fun runApp(server: String, block: (ActivityScenario<MainActivity>, AppModel) -> Unit) {
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        manager.cancelAll()
        if (Build.VERSION.SDK_INT >= 33) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server)
            val session = checkNotNull(SemaphoreHost.current())
            block(scenario, session.model)
        } finally {
            ConnectionService.stop(context)
            until("the service stopped") { !ConnectionService.running }
            runCatching { scenario.close() }
            instrumentation.runOnMainSync {
                val registry = ActivityLifecycleMonitorRegistry.getInstance()
                listOf(Stage.RESUMED, Stage.PAUSED, Stage.STARTED, Stage.STOPPED, Stage.CREATED)
                    .flatMap { registry.getActivitiesInStage(it) }
                    .forEach { it.finish() }
            }
            until("every activity gone", 30_000) {
                listOf(Stage.RESUMED, Stage.PAUSED, Stage.STARTED, Stage.STOPPED, Stage.CREATED).sumOf(::activitiesIn) == 0
            }
            manager.cancelAll()
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }

    @Test
    fun settingsOpenTheThemeSwitchesLiveAndSignOutAsksFirst() {
        val server = argument("server")
        runApp(server) { scenario, model ->
            // The sheet's foot: Settings.
            waitFor(hasContentDescription(LoungeText.ALL) and hasClickAction())
            compose.onNode(hasContentDescription(LoungeText.ALL) and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasTestTag(LoungeTags.SETTINGS))
            compose.onNode(hasTestTag(LoungeTags.SETTINGS)).whenStill(compose).performClick()
            until("the settings list on top") { model.navigator.top == Route.Settings() }
            waitFor(hasTestTag(SettingsTags.LIST))

            // Appearance: the other mode is chosen and the app's theme follows at once.
            compose.onNode(hasTestTag("settings-row-Appearance")).whenStill(compose).performClick()
            until("the appearance section") { model.navigator.top == Route.Settings(SettingsSection.Appearance) }
            val wasDark = model.store.appearance.value.mode == uniffi.semaphore.ThemeMode.DARK
            val other = if (wasDark) "Light" else "Dark"
            waitFor(hasText(other) and hasClickAction())
            compose.onNode(hasText(other) and hasClickAction()).whenStill(compose).performClick()
            until("the theme switched") { (model.store.appearance.value.mode == uniffi.semaphore.ThemeMode.DARK) != wasDark }

            // Back to the list, then Sign out: the question first, nothing signed out yet.
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            until("the list again") { model.navigator.top == Route.Settings() }
            // Below the fold on a phone (About sits above it): scroll it in, then tap.
            DeviceUi.tapListRow(compose, hasTestTag(SettingsTags.SIGN_OUT_ROW), DeviceSignIn.timeoutMs)
            waitFor(hasText(SettingsText.SIGN_OUT_TITLE))
            assertTrue(model.store.session.value is uniffi.semaphore.SessionState.SignedIn)
            compose.onNode(hasText(SettingsText.SIGN_OUT) and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasText(SignInText.SIGN_IN) and hasClickAction())
            until("signed out") { model.store.session.value !is uniffi.semaphore.SessionState.SignedIn }
        }
    }
}
