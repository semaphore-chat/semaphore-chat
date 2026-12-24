// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit

import android.os.Looper
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.withContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * [collectOnMain] under the Compose test rule, whose coroutines run unconfined (#972): a value a
 * worker thread sets, as CoreStore's collector on `Dispatchers.Default` does, reaches the
 * composition's state on the main thread. With plain `collectAsState()` the collector resumes on
 * the worker, writes the state there and sends the snapshot's apply notifications from it; on the
 * emulator the recomposer then ran the whole frame on that worker (DeviceNotifyTest's
 * `CalledFromWrongThreadException` from the window insets effect). Here the test clock still
 * defers the frame itself, so the write and the notification are what is asserted.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class MainThreadTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun aValueSetOnAWorkerIsComposedOnTheMainThread() {
        val flow = MutableStateFlow(0)
        val composedOn = CopyOnWriteArrayList<Thread>()
        compose.setContent {
            val value by flow.collectOnMain()
            composedOn += Thread.currentThread()
            // A screen that appears with the value, as one does when the session changes: its
            // insets are read (a DisposableEffect that asks the view to apply them).
            if (value > 0) {
                Box(Modifier.safeDrawingPadding()) { BasicText("value $value") }
            }
        }
        compose.waitForIdle()

        val wrote = CopyOnWriteArrayList<Thread>()
        val applied = CopyOnWriteArrayList<Thread>()
        val writes = Snapshot.registerGlobalWriteObserver { wrote += Thread.currentThread() }
        val applies = Snapshot.registerApplyObserver { _, _ -> applied += Thread.currentThread() }
        val worker = Executors.newSingleThreadExecutor { Thread(it, "model-worker") }
        try {
            (1..5).forEach { value -> worker.submit { flow.value = value }.get() }
        } finally {
            worker.shutdown()
        }
        try {
            compose.waitUntilAtLeastOneExists(hasText("value 5"), 5_000)
        } finally {
            writes.dispose()
            applies.dispose()
        }

        // By identity: coroutine debug mode appends the coroutine to a thread's name.
        val main = Looper.getMainLooper().thread
        fun off(threads: List<Thread>) = threads.filter { it !== main }.map { it.name.substringBefore(" @") }.distinct()
        assertTrue("the state was written", wrote.isNotEmpty())
        assertEquals("state written off the main thread", emptyList<String>(), off(wrote))
        assertEquals("apply notifications sent off the main thread", emptyList<String>(), off(applied))
        assertEquals("compositions off the main thread", emptyList<String>(), off(composedOn))
    }

    /** An effect that waits on a worker: its writes and its end stay on the main thread (#1500). */
    @Test
    fun anEffectThatWaitsOnAWorkerCarriesOnOnTheMainThread() {
        val applied = CopyOnWriteArrayList<Thread>()
        val applies = Snapshot.registerApplyObserver { _, _ -> applied += Thread.currentThread() }
        try {
            compose.setContent {
                var value by remember { mutableIntStateOf(0) }
                UiEffect(Unit) {
                    repeat(5) {
                        withContext(Dispatchers.IO) { Thread.sleep(5) }
                        value++
                    }
                }
                BasicText("value $value")
            }
            compose.waitUntilAtLeastOneExists(hasText("value 5"), 5_000)
        } finally {
            applies.dispose()
        }
        val main = Looper.getMainLooper().thread
        assertTrue("the state was applied", applied.isNotEmpty())
        assertEquals("apply notifications sent off the main thread", emptyList<Thread>(), applied.filter { it !== main })
    }
}
