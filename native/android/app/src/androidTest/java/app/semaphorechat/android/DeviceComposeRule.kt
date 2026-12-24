// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.os.Looper
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import java.util.concurrent.CopyOnWriteArrayList
import org.junit.runner.Description
import org.junit.runners.model.Statement

/**
 * The Compose rule of every device test: [createEmptyComposeRule], and the test fails when a
 * thread other than main sent Compose's apply notifications. Under the rule the app's composition
 * coroutines run unconfined, so one a worker resumes carries on on the worker; now and then the
 * test clock then runs a whole frame there, and the app crashes in a layout, a draw or a dispose
 * that has nothing to do with it (#972, #1500). The frame is rare, the notification is not: it is
 * what is checked. The fix is UiEffect, collectOnMain or launch(UiDispatcher) (kit/MainThread.kt)
 * where the reported coroutine starts.
 */
internal fun deviceComposeRule(): ComposeTestRule = MainThreadComposeRule(createEmptyComposeRule())

private class MainThreadComposeRule(private val rule: ComposeTestRule) : ComposeTestRule by rule {
    override fun apply(base: Statement, description: Description): Statement {
        val inner = rule.apply(base, description)
        return object : Statement() {
            override fun evaluate() {
                val off = CopyOnWriteArrayList<Throwable>()
                val main = Looper.getMainLooper().thread
                val observer = Snapshot.registerApplyObserver { changed, _ ->
                    val thread = Thread.currentThread()
                    if (thread !== main) off += Throwable("on ${thread.name}, changed: ${changed.take(5).map { "$it".take(200) }}")
                }
                try {
                    inner.evaluate()
                } finally {
                    observer.dispose()
                }
                off.firstOrNull()?.let {
                    // In the message, not only as the cause: Gradle's report prints nothing else (#1650).
                    throw AssertionError(
                        "Compose state was applied off the main thread ${off.size} times (kit/MainThread.kt); the first ${it.stackTraceToString()}",
                        it,
                    )
                }
            }
        }
    }
}
