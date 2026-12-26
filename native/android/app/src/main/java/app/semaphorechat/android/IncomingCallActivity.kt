// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.KeyguardManager
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.LocalAvatarImages
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.voice.IncomingCallScreen
import app.semaphorechat.android.telecom.AnswerStep
import app.semaphorechat.android.telecom.Answers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch

/**
 * The full-screen ring the call notification opens on a locked or idle phone. It shows over the
 * lock screen and turns the screen on, but holds nothing but the ring: who is calling, Answer and
 * Decline. Answer asks the system to unlock first and only then opens [MainActivity], so the chats
 * never show over the lock screen. It closes when its ring stops ([ActiveRings]).
 *
 * A call answered from a headset, car or watch (Telecom's answer, #1008) is joined by the session
 * ([Answers]), not by this screen: the microphone opens only while a screen of ours is resumed, so
 * all this one does is say that it is, and draw "Answering" until the answer is over. Recreating,
 * stopping or closing it changes nothing about a join that has begun.
 */
class IncomingCallActivity : ComponentActivity() {
    private val ring = MutableStateFlow<Ring?>(null)
    private var ringEnd: Job? = null

    /**
     * This screen counts as the app on screen: only once an answer joins from it. As a plain ring
     * it must not, or the ring would move into the app, which isn't showing.
     */
    private var counted = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT >= 27) {
            setShowWhenLocked(true)
            setTurnScreenOn(true)
        } else {
            @Suppress("DEPRECATION")
            window.addFlags(WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED or WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON)
        }
        counted = savedInstanceState?.getBoolean(COUNTED) == true
        if (!show(intent)) {
            finish()
            return
        }
        joinAnswersWhileResumed {
            counted = true
            SemaphoreHost.foregrounded(this)
        }
        // Closes when nothing is left to show: the ring stopped (answered elsewhere, declined,
        // cancelled, timed out) and no answer is on its way.
        lifecycleScope.launch {
            combine(ActiveRings.shown, Answers.answer, ring) { _, _, _ -> }
                .collect { if (nothingLeft()) finish() }
        }
        setContent {
            CoreTheme(rememberThemePicks(null)) {
                KitRoot {
                    val answer by Answers.answer.collectOnMain()
                    val rung by ring.collectOnMain()
                    val shown = answer?.ring ?: rung ?: return@KitRoot
                    // The caller's picture through the running session's loader, if there is one:
                    // the ring never starts a core of its own, so a cold start shows initials.
                    val avatars = remember(shown.server) { SemaphoreHost.server(shown.server)?.avatars }
                    CompositionLocalProvider(LocalAvatarImages provides (avatars ?: LocalAvatarImages.current)) {
                        IncomingCallScreen(
                            name = shown.name,
                            isGroup = shown.isGroup,
                            onAnswer = { answer(shown) },
                            onDecline = { decline(shown) },
                            picture = shown.picture,
                            answering = answer != null,
                        )
                    }
                }
            }
        }
    }

    /**
     * Whether nothing is left to show, read now: `combine` can pair the ring's end with the answer as
     * it was before it (#1539). The ring first: an answer is recorded before its ring is withdrawn,
     * so a ring that is gone because it was answered always finds its answer.
     */
    private fun nothingLeft(): Boolean {
        val stopped = ring.value?.key !in ActiveRings.shown.value
        return stopped && Answers.answer.value == null
    }

    /** The one instance: a later ring, or the answer to this one, arrives here. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        show(intent)
    }

    /** Shows the ring in [intent] and closes at its end, whatever else is or isn't posted. */
    private fun show(intent: Intent): Boolean {
        val next = RingExtras.of(this, intent.extras) ?: return false
        ring.value = next
        ringEnd?.cancel()
        ringEnd = lifecycleScope.launch {
            awaitRingEnd(next.expiresAtMs)
            if (Answers.answer.value == null) finish()
        }
        return true
    }

    override fun onStart() {
        super.onStart()
        if (counted) SemaphoreHost.foregrounded(this)
    }

    override fun onStop() {
        super.onStop()
        if (!counted) return
        SemaphoreHost.backgroundedNow(this, isChangingConfigurations)
        if (!isChangingConfigurations) counted = false
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(COUNTED, counted)
    }

    private fun answer(ring: Ring) {
        val open = {
            startActivity(IncomingCallNotification.answerIntent(this, ring))
            finish()
        }
        val keyguard = getSystemService(KeyguardManager::class.java)
        if (keyguard == null || !keyguard.isKeyguardLocked) {
            open()
            return
        }
        keyguard.requestDismissKeyguard(
            this,
            object : KeyguardManager.KeyguardDismissCallback() {
                override fun onDismissSucceeded() = open()
            },
        )
    }

    private fun decline(ring: Ring) {
        sendBroadcast(IncomingCallNotification.declineIntent(this, ring))
        finish()
    }
}

/** Whether the screen counted as the app on screen, kept over a recreation. */
private const val COUNTED = "counted"

/**
 * While this activity is resumed, an answer from the system that waits for a screen joins from it
 * ([Answers]). [beforeJoin] runs first: the app must count as on screen by then, or the call
 * service would wait for the next time it is.
 */
internal fun ComponentActivity.joinAnswersWhileResumed(beforeJoin: () -> Unit = {}) {
    lifecycleScope.launch {
        repeatOnLifecycle(Lifecycle.State.RESUMED) {
            Answers.screenResumed(this@joinAnswersWhileResumed)
            try {
                Answers.answer.collect { answer ->
                    if (answer?.step == AnswerStep.WaitingForScreen) {
                        beforeJoin()
                        Answers.joinNow()
                    }
                }
            } finally {
                Answers.screenPaused(this@joinAnswersWhileResumed)
            }
        }
    }
}

/** Returns when the ring is over ([ringRemainingMs] from [nowMs]); at once for one that already is. */
internal suspend fun awaitRingEnd(expiresAtMs: Long, nowMs: () -> Long = System::currentTimeMillis) {
    delay(ringRemainingMs(expiresAtMs, nowMs()))
}
