// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.KeyguardManager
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
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * The full-screen ring the call notification opens on a locked or idle phone. It shows over the
 * lock screen and turns the screen on, but holds nothing but the ring: who is calling, Answer and
 * Decline. Answer asks the system to unlock first and only then opens [MainActivity], so the chats
 * never show over the lock screen. It closes when its ring stops ([ActiveRings]).
 */
class IncomingCallActivity : ComponentActivity() {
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
        // The ring's own end, whatever else is or isn't posted.
        lifecycleScope.launch {
            awaitRingEnd(ring.expiresAtMs)
            finish()
        }
        setContent {
            CoreTheme(DEFAULT_APPEARANCE) {
                KitRoot {
                    val shown by ActiveRings.shown.collectOnMain()
                    // The ring stopped (answered elsewhere, declined, cancelled, timed out).
                    LaunchedEffect(shown) { if (ring.dmGroupId !in shown) finish() }
                    // The caller's picture through the running session's loader, if there is one:
                    // the ring never starts a core of its own, so a cold start shows initials.
                    val avatars = remember { SemaphoreHost.current()?.let { avatarImages(it.avatars) } }
                    CompositionLocalProvider(LocalAvatarImages provides (avatars ?: LocalAvatarImages.current)) {
                        IncomingCallScreen(
                            name = ring.name,
                            isGroup = ring.isGroup,
                            onAnswer = { answer(ring) },
                            onDecline = { decline(ring) },
                            picture = ring.picture,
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

    private fun decline(ring: Ring) {
        sendBroadcast(IncomingCallNotification.declineIntent(this, ring))
        finish()
    }
}

/** Returns when the ring is over ([ringRemainingMs] from [nowMs]); at once for one that already is. */
internal suspend fun awaitRingEnd(expiresAtMs: Long, nowMs: () -> Long = System::currentTimeMillis) {
    delay(ringRemainingMs(expiresAtMs, nowMs()))
}
