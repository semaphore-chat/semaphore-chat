// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import uniffi.semaphore.SemaphoreCore

/**
 * What the call's controls ask core to do: leave the room, or turn the mic off and on. Core in the
 * app, a fake in [CallServiceRobolectricTest].
 */
interface CallControls {
    suspend fun leave()

    suspend fun setMuted(muted: Boolean)
}

/** [CallControls] over the generated [SemaphoreCore]. */
class CoreCallControls(private val core: () -> SemaphoreCore?) : CallControls {
    override suspend fun leave() {
        core()?.let { runCatching { it.leaveVoice() } }
    }

    override suspend fun setMuted(muted: Boolean) {
        core()?.let { runCatching { it.setMuted(muted) } }
    }
}

/**
 * Keeps a call alive while the app is not on screen: a foreground service of its own, with a
 * different lifetime and start rule from [ConnectionService]. Started for a call with the room's
 * name and whether the mic is allowed; the microphone foreground type is used only then, so a
 * listen-only join (or a denied `RECORD_AUDIO`) is `mediaPlayback` alone.
 *
 * Its notification's Leave action leaves the call and stops it; its Mute/Unmute action toggles
 * core's mute. The app stops it with [ACTION_STOP] when the call is over elsewhere. While it
 * runs, [SemaphoreHost.inCall] leaves core connected when the app goes to the background.
 *
 * A foreground service may run without `POST_NOTIFICATIONS` (its notification is not shown, but
 * the service exists), so this never refuses to start for the permission, unlike
 * [ConnectionService]. `START_NOT_STICKY`: a process the system ends stays ended.
 */
class CallService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    private lateinit var controls: CallControls
    private var room = ""
    private var micAllowed = true
    private var muted = false

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        controls = controlsForTest ?: CoreCallControls { SemaphoreHost.current()?.host?.core() }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_LEAVE -> {
                Log.i(TAG, "leave asked")
                // Runs even if the stop below destroys this service before core answers.
                scope.launch(NonCancellable) { controls.leave() }
                stop()
                return START_NOT_STICKY
            }
            ACTION_TOGGLE_MUTE -> {
                if (micAllowed) {
                    muted = !muted
                    scope.launch { controls.setMuted(muted) }
                    runCatching {
                        getSystemService(NotificationManager::class.java)
                            .notify(NOTIFICATION_ID, notification())
                    }
                }
                return START_NOT_STICKY
            }
            ACTION_STOP -> {
                Log.i(TAG, "stop asked")
                stop()
                return START_NOT_STICKY
            }
        }
        room = intent?.getStringExtra(EXTRA_ROOM).orEmpty()
        micAllowed = intent?.getBooleanExtra(EXTRA_MIC_ALLOWED, true) ?: true
        AndroidNotifier.createChannels(this)
        try {
            ServiceCompat.startForeground(this, NOTIFICATION_ID, notification(), foregroundType(micAllowed))
        } catch (failed: RuntimeException) {
            // A start the system no longer allows: a notification it cannot accept must not end
            // the app.
            Log.w(TAG, "not starting: ${failed.javaClass.simpleName}")
            starting = false
            stopSelf()
            return START_NOT_STICKY
        }
        starting = false
        running = true
        SemaphoreHost.inCall(true)
        Log.i(TAG, "running (mic ${if (micAllowed) "on" else "listen-only"})")
        return START_NOT_STICKY
    }

    private fun notification() = CallNotification.build(this, room, micAllowed, muted)

    private fun stop() {
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        running = false
        starting = false
        stopSelf()
    }

    override fun onDestroy() {
        running = false
        starting = false
        scope.cancel()
        SemaphoreHost.inCall(false)
        Log.i(TAG, "stopped")
        super.onDestroy()
    }

    companion object {
        private const val TAG = "SemaphoreCall"
        const val NOTIFICATION_ID = 0x5e3b

        const val ACTION_LEAVE = "app.semaphorechat.android.action.CALL_LEAVE"
        const val ACTION_TOGGLE_MUTE = "app.semaphorechat.android.action.CALL_TOGGLE_MUTE"
        const val ACTION_STOP = "app.semaphorechat.android.action.CALL_STOP"

        const val EXTRA_ROOM = "room"
        const val EXTRA_MIC_ALLOWED = "mic_allowed"

        /** Whether the service is started (read by the tests). */
        @Volatile
        var running = false
            private set

        /** `startForegroundService` returned and its command has not run yet (read by [stop]). */
        @Volatile
        private var starting = false

        /** A test's core instead of the app's (set before the service is built). */
        @Volatile
        internal var controlsForTest: CallControls? = null

        /** For tests: forget a start or run a previous test left (Robolectric keeps statics). */
        internal fun resetForTest() {
            running = false
            starting = false
            controlsForTest = null
        }

        /**
         * The foreground type: microphone and media playback for a call with the mic, media
         * playback alone for a listen-only join or a denied `RECORD_AUDIO`.
         */
        fun foregroundType(micAllowed: Boolean, sdk: Int = Build.VERSION.SDK_INT): Int = when {
            sdk < 29 -> 0
            micAllowed ->
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
            else -> ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
        }

        /**
         * Starts it for [room]. Call only while the app is visible (Android refuses a foreground
         * service started from the background). No notification-permission check: the service
         * runs either way; the notification is what the permission hides.
         */
        fun start(context: Context, room: String, micAllowed: Boolean) {
            starting = true
            try {
                ContextCompat.startForegroundService(
                    context,
                    Intent(context, CallService::class.java)
                        .putExtra(EXTRA_ROOM, room)
                        .putExtra(EXTRA_MIC_ALLOWED, micAllowed),
                )
            } catch (refused: IllegalStateException) {
                starting = false
                Log.w(TAG, "not starting: ${refused.javaClass.simpleName}")
            }
        }

        /**
         * Stops it (the call ended elsewhere). While a start is still on its way the stop goes as
         * a command that runs after it: stopping before `startForeground` is what Android kills
         * the app for.
         */
        fun stop(context: Context) {
            val intent = Intent(context, CallService::class.java).setAction(ACTION_STOP)
            if (running || starting) {
                try {
                    context.startService(intent)
                    return
                } catch (refused: IllegalStateException) {
                    Log.w(TAG, "stop not sent as a command: ${refused.javaClass.simpleName}")
                }
            }
            context.stopService(intent)
        }
    }
}
