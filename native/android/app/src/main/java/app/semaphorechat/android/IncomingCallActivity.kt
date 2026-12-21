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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.lifecycle.lifecycleScope
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.LocalAvatarImages
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.voice.IncomingCallScreen
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.telecom.AnsweringCalls
import app.semaphorechat.android.telecom.TelecomRuntime
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.launch

/**
 * The full-screen ring the call notification opens on a locked or idle phone. It shows over the
 * lock screen and turns the screen on, but holds nothing but the ring: who is calling, Answer and
 * Decline. Answer asks the system to unlock first and only then opens [MainActivity], so the chats
 * never show over the lock screen. It closes when its ring stops ([ActiveRings]).
 *
 * A call answered from a headset, car or watch (Telecom's answer, #1008) has no unlocking user and
 * no activity to join from, and the spike showed a join from the background cannot open the
 * microphone. So that answer ends here, in the "Answering" state ([AnsweringCalls]): the buttons
 * go, this screen is what is visible, and once it is it joins the call (the call service then
 * starts as microphone|phoneCall) and closes. A failed join tells Telecom's controller.
 */
class IncomingCallActivity : ComponentActivity() {
    /** This screen told the host the app is on screen, for an answer's join; told back when it stops. */
    private var hostForeground = false

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        // An answer from the system for the ring this screen shows (or a later ring's screen).
        RingExtras.of(intent.extras)?.takeIf { intent.getBooleanExtra(IncomingCallNotification.EXTRA_ANSWERING, false) }
            ?.let { AnsweringCalls.begin(it, intent.getBooleanExtra(IncomingCallNotification.EXTRA_VIDEO, false)) }
    }

    override fun onStart() {
        super.onStart()
        RingExtras.of(intent.extras)?.let { RingScreens.opened(it.dmGroupId) }
    }

    override fun onStop() {
        super.onStop()
        RingExtras.of(intent.extras)?.let { RingScreens.closed(it.dmGroupId) }
        if (hostForeground) {
            hostForeground = false
            SemaphoreHost.backgroundedNow()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT >= 27) {
            setShowWhenLocked(true)
            setTurnScreenOn(true)
        } else {
            @Suppress("DEPRECATION")
            window.addFlags(WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED or WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON)
        }
        val ring = RingExtras.of(intent.extras)
        if (ring == null) {
            finish()
            return
        }
        if (intent.getBooleanExtra(IncomingCallNotification.EXTRA_ANSWERING, false)) {
            AnsweringCalls.begin(ring, intent.getBooleanExtra(IncomingCallNotification.EXTRA_VIDEO, false))
        }
        // An answer from the system for this ring: joined from here. Not from the composition: its
        // frames stop while the display is off, and the join must not wait for them.
        lifecycleScope.launch {
            AnsweringCalls.requests.collect { requests ->
                val request = requests[ring.dmGroupId] ?: return@collect
                if (AnsweringCalls.claim(ring.dmGroupId)) {
                    AppLog.i(TAG, "answering: this screen takes the join")
                    joinAnswered(request)
                }
            }
        }
        // The ring's own end, whatever else is or isn't posted. An answered ring is no longer a ring.
        lifecycleScope.launch {
            awaitRingEnd(ring.expiresAtMs)
            if (ring.dmGroupId !in AnsweringCalls.requests.value) finish()
        }
        setContent {
            CoreTheme(DEFAULT_APPEARANCE) {
                KitRoot {
                    val shown by ActiveRings.shown.collectOnMain()
                    val requests by AnsweringCalls.requests.collectOnMain()
                    val request = requests[ring.dmGroupId]
                    // The ring stopped (answered elsewhere, declined, cancelled, timed out). Not for an
                    // answer from the system: it ends the ring itself, and this screen joins.
                    LaunchedEffect(shown, request) { if (request == null && ring.dmGroupId !in shown) finish() }
                    // The caller's picture through the running session's loader, if there is one:
                    // the ring never starts a core of its own, so a cold start shows initials.
                    val avatars = remember { SemaphoreHost.current()?.avatars }
                    CompositionLocalProvider(LocalAvatarImages provides (avatars ?: LocalAvatarImages.current)) {
                        IncomingCallScreen(
                            name = ring.name,
                            isGroup = ring.isGroup,
                            onAnswer = { answer(ring) },
                            onDecline = { decline(ring) },
                            picture = ring.picture,
                            answering = request != null,
                        )
                    }
                }
            }
        }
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

    /**
     * Joins the call a Telecom answer asked for, with this screen as the visible window the
     * microphone needs, then closes. A join that does not connect tells the controller, which
     * disconnects the Telecom call with an error.
     */
    private suspend fun joinAnswered(request: AnsweringCalls.Request) {
        val ring = request.ring
        var joined = false
        try {
            if (!hostForeground) {
                hostForeground = true
                SemaphoreHost.foregrounded()
            }
            val session = SemaphoreHost.get(applicationContext)
            val decision = session.voice.pressDmJoin(ring.dmGroupId, ring.name, request.video, voicePermissionState())
            AppLog.i(TAG, "answering: join pressed ($decision)")
            if (decision != VoiceJoinDecision.RequestPermissions) {
                joined = withTimeoutOrNull(JOIN_TIMEOUT_MS) {
                    session.voice.call.first { it?.status == CallStatus.Connected }
                } != null
            }
        } catch (cancelled: kotlinx.coroutines.CancellationException) {
            throw cancelled
        } catch (failed: Exception) {
            AppLog.w(TAG, "answering: the join failed (${failed.javaClass.simpleName})")
        }
        AppLog.i(TAG, if (joined) "answering: joined" else "answering: not joined")
        if (!joined) TelecomRuntime.controller?.answerFailed(ring.dmGroupId)
        AnsweringCalls.end(ring.dmGroupId)
        IncomingCallNotification.withdrawAnswering(applicationContext, ring.dmGroupId)
        finish()
    }

    private fun decline(ring: Ring) {
        sendBroadcast(IncomingCallNotification.declineIntent(this, ring))
        finish()
    }
}

private const val TAG = "SemaphoreRing"

/** The DMs whose full-screen ring screen is on screen now (started, not stopped). */
object RingScreens {
    private val open = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()

    fun opened(dmGroupId: String) {
        open.add(dmGroupId)
    }

    fun closed(dmGroupId: String) {
        open.remove(dmGroupId)
    }

    fun isOpen(dmGroupId: String): Boolean = dmGroupId in open
}

/** How long an answered call may take to connect before the answer is given up on. */
private const val JOIN_TIMEOUT_MS = 20_000L

/** Returns when the ring is over ([ringRemainingMs] from [nowMs]); at once for one that already is. */
internal suspend fun awaitRingEnd(expiresAtMs: Long, nowMs: () -> Long = System::currentTimeMillis) {
    delay(ringRemainingMs(expiresAtMs, nowMs()))
}
