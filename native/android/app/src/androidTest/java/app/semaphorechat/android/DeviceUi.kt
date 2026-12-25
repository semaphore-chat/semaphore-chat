// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.os.Build
import android.os.SystemClock
import android.util.Log
import android.view.Choreographer
import android.view.View
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.ViewRootForTest
import androidx.compose.ui.test.ComposeTimeoutException
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.isFocused
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.printToString
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsCompat
import androidx.test.platform.app.InstrumentationRegistry
import java.util.WeakHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Waits until this node holds still, then returns it for the gesture: every tap, long press and
 * swipe in the device tests goes through it (native/scripts/android-device-test.sh refuses a bare
 * one).
 *
 * A gesture is aimed at where the node is when it is read, and delivered a moment later. Typing
 * into a field raises the keyboard, whose inset then moves most of the screen (the centred
 * sign-in island, the composer and the newest rows), and the keyboard starts moving some hundred
 * milliseconds after the typing, which nothing in Compose's own idleness knows about. A tap aimed
 * in between lands where the control was (#1040, #1012).
 */
internal fun SemanticsNodeInteraction.whenStill(
    compose: ComposeTestRule,
    timeoutMs: Long = DeviceSignIn.timeoutMs,
): SemanticsNodeInteraction {
    DeviceUi.awaitStill(compose, this, timeoutMs)
    return this
}

/**
 * What the device tests share for waiting: a wait that says what was on screen when it gave up,
 * and [whenStill]'s wait for a layout that has stopped moving.
 */
@OptIn(ExperimentalTestApi::class)
internal object DeviceUi {
    private const val TAG = "SemaphoreDeviceUi"

    /** Consecutive frames the node's bounds must be unchanged in. */
    private const val STILL_FRAMES = 3

    /**
     * How long the keyboard may disagree with the focus (a field has it and no keyboard shows, or
     * the reverse) before the bounds alone decide: a keyboard that is on its way shows within a
     * second even on the CI emulator, and one that never comes (a hardware keyboard) must not
     * hold every tap for the whole timeout.
     */
    private const val KEYBOARD_GRACE_MS = 5_000L

    private val instrumentation = InstrumentationRegistry.getInstrumentation()

    /** Window inset animations running, by decor view. Read and written on the main thread. */
    private val animations = WeakHashMap<View, IntArray>()

    fun waitUntilAtLeastOneExists(compose: ComposeTestRule, matcher: SemanticsMatcher, timeoutMs: Long) =
        waitUntil(compose, timeoutMs, "at least one node matching ${matcher.description}") {
            compose.onAllNodes(matcher).fetchSemanticsNodes().isNotEmpty()
        }

    /**
     * Taps a row of a scrolling list (Community settings' sections, say): scrolled into view
     * first, since a row below the fold exists in the tree but a tap at its centre misses it.
     * The list grows as features land, so no row is assumed to be on screen.
     */
    fun tapListRow(compose: ComposeTestRule, matcher: SemanticsMatcher, timeoutMs: Long) {
        waitUntilAtLeastOneExists(compose, matcher, timeoutMs)
        compose.onNode(matcher).performScrollTo()
        compose.onNode(matcher).whenStill(compose).performClick()
    }

    fun waitUntilExactlyOneExists(compose: ComposeTestRule, matcher: SemanticsMatcher, timeoutMs: Long) =
        waitUntil(compose, timeoutMs, "exactly one node matching ${matcher.description}") {
            compose.onAllNodes(matcher).fetchSemanticsNodes().size == 1
        }

    fun waitUntilDoesNotExist(compose: ComposeTestRule, matcher: SemanticsMatcher, timeoutMs: Long) =
        waitUntil(compose, timeoutMs, "no node matching ${matcher.description}") {
            compose.onAllNodes(matcher).fetchSemanticsNodes().isEmpty()
        }

    fun waitUntil(compose: ComposeTestRule, timeoutMs: Long, condition: () -> Boolean) =
        waitUntil(compose, timeoutMs, "the condition", condition)

    /** Whether any node matches now; false while no compose hierarchy is attached. */
    fun exists(compose: ComposeTestRule, matcher: SemanticsMatcher): Boolean =
        try {
            compose.onAllNodes(matcher).fetchSemanticsNodes().isNotEmpty()
        } catch (e: IllegalStateException) {
            if (!isNoHierarchy(e)) throw e
            false
        }

    /**
     * Compose's node queries throw this while no activity has a compose hierarchy attached: the
     * moment between one activity going and the next one's content arriving (the share test
     * starts ShareActivity in a new task), or the last test's activity still detaching (#1265).
     * That is "not yet", not a failure. Only this message: any other exception is a real one.
     */
    private fun isNoHierarchy(e: IllegalStateException) = e.message?.contains("No compose hierarchies found") == true

    /**
     * Polls [condition] until [timeoutMs]. A poll that finds no compose hierarchy counts as not
     * yet; when the wait runs out with that as the last answer, it fails with that exception as
     * the cause and says what was waited for.
     */
    private fun waitUntil(compose: ComposeTestRule, timeoutMs: Long, what: String, condition: () -> Boolean) {
        var noHierarchy: IllegalStateException? = null
        try {
            compose.waitUntil(timeoutMs) {
                try {
                    condition().also { noHierarchy = null }
                } catch (e: IllegalStateException) {
                    if (!isNoHierarchy(e)) throw e
                    noHierarchy = e
                    false
                }
            }
        } catch (timeout: ComposeTimeoutException) {
            val stuck = noHierarchy
            if (stuck != null) {
                throw timedOut(compose, "Waited ${timeoutMs / 1000}s for $what, and no compose hierarchy was attached (${stuck.message})", stuck)
            }
            // What was waited for goes first: Gradle prints the message's first line only (#1678).
            throw timedOut(compose, "timed out waiting for $what (${timeout.message})", timeout)
        } finally {
            // Before the next thing is typed: an inset animation is counted from its start.
            watchInsetAnimations(compose)
        }
    }

    /**
     * What a wait that gave up throws: [message], then what was on screen. A bare timeout names
     * the condition only, which cannot tell a slow screen from a wrong one, or no row from two.
     * The Gradle console prints the first lines only: the whole tree is in the result XML.
     */
    fun timedOut(compose: ComposeTestRule, message: String, cause: Throwable? = null): AssertionError =
        AssertionError("$message. On screen:\n${screen(compose)}", cause)

    /** Every window's semantics tree (a dialog or a sheet is a root of its own). */
    fun screen(compose: ComposeTestRule): String =
        runCatching { compose.onAllNodes(isRoot()).printToString(maxDepth = Int.MAX_VALUE) }
            .getOrElse { "(no semantics tree: ${it.message})" }

    private data class Sample(
        val bounds: Rect,
        val keyboardShown: Boolean,
        val keyboardInset: Int,
        val animating: Boolean,
        val layoutPending: Boolean,
    )

    fun awaitStill(compose: ComposeTestRule, node: SemanticsNodeInteraction, timeoutMs: Long) {
        val start = SystemClock.uptimeMillis()
        var unsettledSince = -1L
        var warned = false
        var last: Sample? = null
        var still = 0
        while (true) {
            val keyboardWanted = runCatching {
                compose.onAllNodes(isFocused() and hasSetTextAction()).fetchSemanticsNodes().isNotEmpty()
            }.getOrDefault(false)
            val sample = sample(compose, node)
            val now = SystemClock.uptimeMillis()

            // The keyboard is on its way in or out: asked for and not shown yet, or moving.
            val unsettled = sample.animating || keyboardWanted != sample.keyboardShown
            if (!unsettled) unsettledSince = -1 else if (unsettledSince < 0) unsettledSince = now
            val waitedOut = unsettled && now - unsettledSince >= KEYBOARD_GRACE_MS
            if (waitedOut && !warned) {
                warned = true
                Log.w(TAG, "the keyboard never settled (wanted=$keyboardWanted, $sample): going by the bounds alone")
            }

            val unmoved = last?.let { it.bounds == sample.bounds && it.keyboardInset == sample.keyboardInset } == true
            still = if ((!unsettled || waitedOut) && !sample.layoutPending && unmoved) still + 1 else 0
            last = sample
            // The first sample has nothing to compare with, so STILL_FRAMES matches are that many
            // frames after it.
            if (still >= STILL_FRAMES) return
            if (now - start >= timeoutMs) {
                throw timedOut(compose, "A node to tap never held still in ${timeoutMs / 1000}s (keyboard wanted=$keyboardWanted, $sample)")
            }
            awaitFrame()
        }
    }

    private fun sample(compose: ComposeTestRule, node: SemanticsNodeInteraction): Sample {
        val semantics = node.fetchSemanticsNode("Failed: the node to tap is not on screen.")
        var sample: Sample? = null
        compose.runOnUiThread {
            val view = (semantics.root as? ViewRootForTest)?.view
            val decor = view?.rootView
            if (decor != null) watch(decor)
            val insets = view?.let(ViewCompat::getRootWindowInsets)
            sample = Sample(
                bounds = semantics.boundsInWindow,
                keyboardShown = insets?.isVisible(WindowInsetsCompat.Type.ime()) == true,
                keyboardInset = insets?.getInsets(WindowInsetsCompat.Type.ime())?.bottom ?: 0,
                animating = (decor?.let { animations[it] }?.get(0) ?: 0) > 0,
                layoutPending = view?.isLayoutRequested == true,
            )
        }
        return sample!!
    }

    /** Counts the inset animations of every window on screen from now on. */
    private fun watchInsetAnimations(compose: ComposeTestRule) {
        runCatching {
            val roots = compose.onAllNodes(isRoot()).fetchSemanticsNodes(atLeastOneRootRequired = false)
            compose.runOnUiThread {
                roots.forEach { root -> (root.root as? ViewRootForTest)?.view?.rootView?.let(::watch) }
            }
        }
    }

    /**
     * On the main thread. The decor view carries no animation callback of its own (Compose sets
     * its on the compose view, below it), and this one passes every inset on unchanged.
     */
    private fun watch(decor: View) {
        // Below API 30 the compat callback works by replacing the view's insets listener.
        if (Build.VERSION.SDK_INT < 30 || animations.containsKey(decor)) return
        val running = IntArray(1)
        animations[decor] = running
        ViewCompat.setWindowInsetsAnimationCallback(
            decor,
            object : WindowInsetsAnimationCompat.Callback(WindowInsetsAnimationCompat.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                override fun onPrepare(animation: WindowInsetsAnimationCompat) {
                    running[0]++
                }

                override fun onProgress(
                    insets: WindowInsetsCompat,
                    runningAnimations: MutableList<WindowInsetsAnimationCompat>,
                ): WindowInsetsCompat = insets

                override fun onEnd(animation: WindowInsetsAnimationCompat) {
                    running[0] = (running[0] - 1).coerceAtLeast(0)
                }
            },
        )
    }

    /** The next frame the main thread draws: the layout is compared across these, not across time. */
    private fun awaitFrame() {
        val drawn = CountDownLatch(1)
        instrumentation.runOnMainSync { Choreographer.getInstance().postFrameCallback { drawn.countDown() } }
        drawn.await(5, TimeUnit.SECONDS)
    }
}
