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
 *
 * What the Compose rule itself applies on the test's own thread, before and after the test's body,
 * is not reported: it starts the recomposer there, and at the end cancels it there, which resumes
 * every effect still waiting on that thread. If main has just written some state, the first of them
 * applies it (#1650). No coroutine of the app's chose that thread, and no frame follows.
 */
internal fun deviceComposeRule(): ComposeTestRule = MainThreadComposeRule(createEmptyComposeRule())

private class MainThreadComposeRule(private val rule: ComposeTestRule) : ComposeTestRule by rule {
    override fun apply(base: Statement, description: Description): Statement {
        var testThread: Thread? = null
        var inBody = false // Read on the test's thread only, which is the one that writes it.
        val body = object : Statement() {
            override fun evaluate() {
                inBody = true
                try {
                    base.evaluate()
                } finally {
                    inBody = false
                }
            }
        }
        val inner = rule.apply(body, description)
        return object : Statement() {
            override fun evaluate() {
                testThread = Thread.currentThread()
                val off = CopyOnWriteArrayList<Throwable>()
                val main = Looper.getMainLooper().thread
                val observer = Snapshot.registerApplyObserver { changed, _ ->
                    val thread = Thread.currentThread()
                    val composeRulesOwn = thread === testThread && !inBody
                    if (thread !== main && !composeRulesOwn) {
                        off += Throwable("on ${thread.name}, changed: ${changed.take(5).map { "$it".take(200) }}")
                    }
                }
                try {
                    inner.evaluate()
                } finally {
                    observer.dispose()
                }
                off.firstOrNull()?.let {
                    // All in the message, on one line: of a failure Gradle prints that and one frame (#1650).
                    throw AssertionError(
                        "Compose state was applied off the main thread ${off.size} times (kit/MainThread.kt); the first ${it.message}, at ${placeOf(it)}",
                        it,
                    )
                }
            }
        }
    }
}

/** [at]'s stack on one line, without the frames every apply has: the snapshots' and the coroutines' own. */
private fun placeOf(at: Throwable): String =
    at.stackTrace.map { "$it" }
        .filterNot { "MainThreadComposeRule" in it || PLUMBING.any(it::startsWith) }
        .take(30)
        .joinToString(" < ")

private val PLUMBING = listOf("androidx.compose.runtime.snapshots.", "kotlinx.coroutines.", "kotlin.coroutines.")
