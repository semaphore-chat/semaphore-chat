// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.app.NotificationManager
import android.os.Build
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.screens.LoungeTags
import app.semaphorechat.android.screens.LoungeText
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsSection
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Unfolding and folding a phone (#1192) through the real activity: `wm size` takes the window to a
 * tablet's width and back, each time with `wm density` too (a foldable's two screens differ in
 * density), and MainActivity handles the change without restarting (its configChanges). The
 * activity stays the same instance, and a channel's composer and a settings page's field keep what
 * was typed and their focus. The size and the density are always put back, also on failure.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceUnfoldTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val arguments = InstrumentationRegistry.getArguments()
    private val manager = context.getSystemService(NotificationManager::class.java)

    @Before
    fun initNativeLib() {
        NativeLib.init(context)
        putTheWindowBack()
    }

    @After
    fun putTheWindowBackAfter() {
        putTheWindowBack()
    }

    private fun putTheWindowBack() {
        shell("wm size reset")
        shell("wm density reset")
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
            Thread.sleep(20)
        }
    }

    private fun shell(command: String): String =
        instrumentation.uiAutomation.executeShellCommand(command).use { fd ->
            android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).bufferedReader().readText()
        }

    private fun activitiesIn(stage: Stage): Int {
        var count = 0
        instrumentation.runOnMainSync { count = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(stage).size }
        return count
    }

    /** What the window is made: the physical screen's size, from `wm size`. */
    private val physical: Pair<Int, Int> by lazy {
        val line = shell("wm size").lineSequence().first { it.startsWith("Physical size:") }
        val (w, h) = line.substringAfter(":").trim().split("x").map { it.trim().toInt() }
        w to h
    }

    /** The screen's own density, in dpi, from `wm density`. */
    private val physicalDpi: Int by lazy {
        shell("wm density").lineSequence().first { it.startsWith("Physical density:") }
            .substringAfter(":").trim().toInt()
    }

    /**
     * The window [dp] wide (the phone's own size for [WidthRange.Phone]) at [dpi], once the app has
     * laid out in it. The pixels are computed from [dpi], not from the density the app has now.
     */
    private fun resize(scenario: ActivityScenario<MainActivity>, model: AppModel, to: WidthRange, dp: Int, dpi: Int) {
        shell("wm density $dpi")
        if (to == WidthRange.Phone) {
            shell("wm size reset")
        } else {
            shell("wm size ${dp * dpi / 160}x${physical.second}")
        }
        until("the app in $to at $dpi dpi") {
            model.widthRange.value == to && activity(scenario).resources.configuration.densityDpi == dpi
        }
        compose.waitForIdle()
    }

    /** A signed-in app on a clean slate: [block] drives it; the activity, service and core are torn down after. */
    private fun runApp(server: String, block: (ActivityScenario<MainActivity>, AppModel) -> Unit) {
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        manager.cancelAll()
        // The permission prompt would cover the screens this drives.
        context.getSharedPreferences(NotificationPermission.PREFS, android.content.Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
        if (Build.VERSION.SDK_INT >= 33) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server)
            val session = checkNotNull(SemaphoreHost.current())
            block(scenario, session.model)
        } finally {
            putTheWindowBack()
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

    private fun activity(scenario: ActivityScenario<MainActivity>): MainActivity {
        lateinit var found: MainActivity
        scenario.onActivity { found = it }
        return found
    }

    /** Through the sizes and densities of a phone that unfolds to a tablet and folds again; [check] runs in each. */
    private fun unfoldAndFold(
        scenario: ActivityScenario<MainActivity>,
        model: AppModel,
        first: MainActivity,
        check: () -> Unit,
    ) {
        // A phone is never made wider than it is by a lower density, so its steps use a higher one.
        val steps = listOf(
            Triple(WidthRange.Compact, 800, physicalDpi * 5 / 4),
            Triple(WidthRange.Phone, 0, physicalDpi * 9 / 8),
            Triple(WidthRange.Wide, 1250, physicalDpi * 4 / 5),
            Triple(WidthRange.Phone, 0, physicalDpi),
        )
        for ((range, dp, dpi) in steps) {
            resize(scenario, model, range, dp, dpi)
            assertSame("the activity was not recreated at $range", first, activity(scenario))
            assertEquals(androidx.lifecycle.Lifecycle.State.RESUMED, scenario.state)
            check()
        }
    }

    @Test
    fun aChannelAndASettingsPageKeepWhatWasTypedAndTheirFocusWhenThePhoneUnfoldsAndFolds() {
        val server = argument("server")
        runApp(server) { scenario, model ->
            val first = activity(scenario)
            until("the app as a phone") { model.widthRange.value == WidthRange.Phone }

            // A channel, a draft in its composer.
            waitFor(hasText("general") and hasClickAction())
            compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
            val composer = hasTestTag(ComposerText.FIELD_TAG)
            waitFor(composer)
            compose.onNode(composer).whenStill(compose).performClick()
            compose.onNode(composer).performTextInput("a draft over a fold")
            compose.onNode(composer).assertIsFocused()
            unfoldAndFold(scenario, model, first) {
                waitFor(composer)
                compose.onNode(composer).assertTextContains("a draft over a fold", substring = true)
                compose.onNode(composer).assertIsFocused()
            }

            // Back to the channel list, then Settings > Profile and an edited field.
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            waitFor(hasContentDescription(LoungeText.ALL) and hasClickAction())
            compose.onNode(hasContentDescription(LoungeText.ALL) and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasTestTag(LoungeTags.SETTINGS))
            compose.onNode(hasTestTag(LoungeTags.SETTINGS)).whenStill(compose).performClick()
            waitFor(hasTestTag("settings-row-Profile"))
            compose.onNode(hasTestTag("settings-row-Profile")).whenStill(compose).performClick()
            until("the profile section") { model.navigator.top == Route.Settings(SettingsSection.Profile) }
            val field = hasTestTag("profile-bio")
            val bio = hasSetTextAction() and hasAnyAncestor(field)
            waitFor(field)
            compose.onNode(field).performScrollTo()
            compose.onNode(bio).whenStill(compose).performClick()
            compose.onNode(bio).performTextInput("typed over a fold")
            compose.onNode(bio).assertIsFocused()
            unfoldAndFold(scenario, model, first) {
                waitFor(bio)
                compose.onNode(bio).assertTextContains("typed over a fold", substring = true)
                compose.onNode(bio).assertIsFocused()
                // Still the same page, not a list or another section.
                assertEquals(Route.Settings(SettingsSection.Profile), model.navigator.top)
            }
        }
    }
}
