// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.os.Handler
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.snapshots.Snapshot
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.awaitCancellation
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.Description
import org.junit.runner.RunWith
import org.junit.runners.model.Statement

/** What [deviceComposeRule] reports and what it leaves alone, each run as a test of its own under it. */
@RunWith(AndroidJUnit4::class)
class DeviceComposeRuleTest {
    private fun underTheRule(body: () -> Unit) {
        val base = object : Statement() {
            override fun evaluate() = body()
        }
        deviceComposeRule().apply(base, Description.createTestDescription(javaClass, "inner")).evaluate()
    }

    /** An effect a worker resumes writes on the worker: the bug the rule is for, named in the message itself. */
    @Test
    fun anEffectAWorkerResumesIsReportedWithItsPlace() {
        val state = mutableIntStateOf(0)
        val error = assertThrows(AssertionError::class.java) {
            underTheRule {
                val waiting = CountDownLatch(1)
                val wake = CompletableDeferred<Unit>()
                ActivityScenario.launch(ComponentActivity::class.java).use { scenario ->
                    scenario.onActivity {
                        it.setContent {
                            LaunchedEffect(Unit) {
                                waiting.countDown()
                                wake.await()
                                state.intValue = 41
                            }
                        }
                    }
                    assertTrue("the effect started", waiting.await(30, TimeUnit.SECONDS))
                    // The worker's write also wakes main, which could apply it first: hold main until
                    // the worker is done.
                    val held = CountDownLatch(1)
                    val done = CountDownLatch(1)
                    Handler(Looper.getMainLooper()).post {
                        held.countDown()
                        done.await(10, TimeUnit.SECONDS)
                    }
                    assertTrue("main is held", held.await(30, TimeUnit.SECONDS))
                    Thread({ wake.complete(Unit) }, "a-worker").apply { start() }.join(30_000)
                    done.countDown()
                }
            }
        }
        val message = error.message.orEmpty()
        assertTrue(message, "on a-worker" in message && "value=41" in message)
        assertTrue(message, javaClass.name in message)
        assertTrue("on one line, for Gradle's report: $message", '\n' !in message)
    }

    /**
     * When the body is over, the Compose rule cancels the recomposer on the test's own thread, and
     * a state written just before is applied there: no coroutine of the app's (#1650). Main is held
     * meanwhile, or it could apply the state first.
     */
    @Test
    fun theRulesOwnTeardownIsNotReported() {
        val state = mutableIntStateOf(0)
        val waiting = CountDownLatch(1)
        val held = CountDownLatch(1)
        val applied = CountDownLatch(1)
        val testThread = Thread.currentThread()
        val observer = Snapshot.registerApplyObserver { changed, _ ->
            if (Thread.currentThread() === testThread && state in changed) applied.countDown()
        }
        // Not closed in the body: the composition must still be there when the rule cancels it.
        var scenario: ActivityScenario<ComponentActivity>? = null
        try {
            underTheRule {
                scenario = ActivityScenario.launch(ComponentActivity::class.java).onActivity {
                    it.setContent {
                        LaunchedEffect(Unit) {
                            waiting.countDown()
                            awaitCancellation()
                        }
                    }
                }
                assertTrue("the effect started", waiting.await(30, TimeUnit.SECONDS))
                Handler(Looper.getMainLooper()).post {
                    held.countDown()
                    applied.await(10, TimeUnit.SECONDS)
                }
                assertTrue("main is held", held.await(30, TimeUnit.SECONDS))
                state.intValue = 41
            }
            assertEquals("the teardown applied the state on the test's thread", 0L, applied.count)
        } finally {
            applied.countDown()
            observer.dispose()
            scenario?.close()
        }
    }

    /** Only the Compose rule's own steps are left alone: the same thread is reported in the body. */
    @Test
    fun theTestsOwnThreadIsReportedInTheBody() {
        val state = mutableIntStateOf(0)
        val error = assertThrows(AssertionError::class.java) {
            underTheRule {
                InstrumentationRegistry.getInstrumentation().waitForIdleSync()
                // One snapshot's apply tells the observers on the thread that applies it.
                Snapshot.withMutableSnapshot { state.intValue = 41 }
            }
        }
        assertTrue(error.message.orEmpty(), "value=41" in error.message.orEmpty())
    }
}
